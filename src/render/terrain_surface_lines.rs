//! Bracket, LaserDraw, EBolt, Wave and LineTrail edits on the shared snapshot/Z.
//! Per-pixel operations retain registry/segment/raster order. Cross-pixel
//!4BC750 pairs begin a dependency chunk when their inputs have prior writes;
//!independent pairs share a snapshot/resolve, never a pass per pixel.

use super::TerrainDrawRenderer;
use crate::render::line_trail::{LineTrailSegment, ProjectedLine, rasterize};
use crate::render::surface_line::{
    SurfaceDraw, SurfaceLine, SurfaceLineBlend, SurfaceLineViewport,
};

/// A frame-local range in the shared line upload. Display parents and the
/// later Tactical effects pass replay their own ranges against the live Z.
#[derive(Debug, Default, Clone, Copy)]
pub struct SurfaceLineBatch {
    start: usize,
    end: usize,
}

impl SurfaceLineBatch {
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chunk_count(self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

/// Whole-map views can span more than 32767 world pixels. Keep both A
/// coordinates intact. A point (mode 6) carries its signed
/// channels in `strength`, `destination_weight` and `source_x`.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Operation {
    z: u32,
    strength: i32,
    rgb: u32,
    a_sample: [i32; 2],
    mode: u32,
    destination_weight: i32,
    gate_x: i32,
    gate_y: i32,
    source_x: i32,
    source_y: i32,
}

// Eleven scalars: 44-byte storage-array stride in Rust and WGSL, without hidden
// vec2 padding. https://www.w3.org/TR/WGSL/#alignment-and-size
const _: () = assert!(std::mem::size_of::<Operation>() == 44);

fn packed_rgb(rgb: [u8; 3]) -> u32 {
    u32::from(rgb[0]) | (u32::from(rgb[1]) << 8) | (u32::from(rgb[2]) << 16)
}

fn packed_rgb_sum(rgb: u32) -> u32 {
    (rgb & 255) + ((rgb >> 8) & 255) + ((rgb >> 16) & 255)
}

/// Opaque stores over a rectangle clipped to the logical surface; with an A
/// offset, only where the A pixel that far from each pixel is nonzero.
fn opaque_rect(
    rect: [i32; 4],
    word: u16,
    a_offset: Option<[i32; 2]>,
    viewport: SurfaceLineViewport,
    size: [u32; 2],
    subpixel_offset: [f32; 2],
    emit: &mut impl FnMut(&[([i32; 2], Operation)]),
) {
    let logical: [i32; 2] = std::array::from_fn(|axis| {
        ((size[axis] as f32 - subpixel_offset[axis]).max(0.0) / viewport.zoom).ceil() as i32
    });
    let [x, y, w, h] = crate::util::rect::clip_rect(rect, [0, 0, logical[0], logical[1]]);
    for py in y..y + h {
        for px in x..x + w {
            let (mode, sample) = match a_offset {
                Some([dx, dy]) => (10, [px + dx, py + dy]),
                None => (4, [0; 2]),
            };
            emit(&[(
                [px, py],
                Operation {
                    rgb: u32::from(word),
                    a_sample: sample,
                    mode,
                    ..Default::default()
                },
            )]);
        }
    }
}

fn raster_draw(
    draw: SurfaceDraw,
    viewport: SurfaceLineViewport,
    size: [u32; 2],
    subpixel_offset: [f32; 2],
    emit: &mut impl FnMut(&[([i32; 2], Operation)]),
) -> Result<(), crate::render::wave_geometry::WaveRasterError> {
    use crate::render::surface_line::{antialiased_line, ellipse, rasterize_z_clipped};
    let target_sample = |point: [i32; 2]| -> [i32; 2] {
        std::array::from_fn(|axis| {
            let max = (size[axis] as i32 - 1).max(0);
            (((point[axis] as f32 + 0.5) * viewport.zoom + subpixel_offset[axis]).floor() as i32)
                .clamp(0, max)
        })
    };
    let logical_size: [i32; 2] = std::array::from_fn(|axis| {
        ((size[axis] as f32 - subpixel_offset[axis]).max(0.0) / viewport.zoom).ceil() as i32
    });
    let line = match draw {
        SurfaceDraw::OpaqueRect { rect, word } => {
            opaque_rect(rect, word, None, viewport, size, subpixel_offset, emit);
            return Ok(());
        }
        SurfaceDraw::GatedOpaqueRect {
            rect,
            word,
            a_offset,
        } => {
            opaque_rect(
                rect,
                word,
                Some(a_offset),
                viewport,
                size,
                subpixel_offset,
                emit,
            );
            return Ok(());
        }

        SurfaceDraw::Wave(wave) => {
            // Native exactness is zoom1. Other zooms expand the same logical
            // pixels and sample the corresponding logical pixel's center.
            wave.rasterize(
                viewport.clip,
                logical_size,
                logical_size[0],
                // A wave's rows are surface rows. Its depth goes by the same
                // origin as the line stores', which take the clip's row off.
                viewport.z_origin_y.wrapping_sub(viewport.clip[1]),
                |pixel| {
                    use crate::render::wave_geometry::{WaveBlend, WavePolygon};
                    let source = target_sample(pixel.source);
                    let sonic = matches!(wave.polygon, WavePolygon::Sonic(_));
                    let operation = Operation {
                        z: u32::from(pixel.candidate_z),
                        strength: pixel.brightness,
                        mode: if sonic { 9 } else { 7 },
                        source_x: source[0],
                        source_y: source[1],
                        ..Default::default()
                    };
                    // Mode 11 carries ModifyWaveColor's folded terms:
                    // added R/G/B in rgb/a_sample/gate_y, scales in
                    // strength/destination_weight/gate_x.
                    let modify = |color: crate::render::wave_geometry::WaveColor| {
                        let (added, scale) = color.terms(pixel.brightness);
                        Operation {
                            mode: 11,
                            rgb: added[0] as u32,
                            a_sample: [added[1], 0],
                            gate_y: added[2],
                            strength: scale[0],
                            destination_weight: scale[1],
                            gate_x: scale[2],
                            ..operation
                        }
                    };
                    let laser = matches!(wave.polygon, WavePolygon::Laser(_));
                    let operation = match wave.blend {
                        // Draw_Laser 7609E0's stock blend, which Ares
                        // WaveClass_Draw2/Draw3 (10057000/10057040, hooks
                        // 0x760BC2/0x760DE2) keep for disabled colours.
                        WaveBlend::Native | WaveBlend::AresDisabled if laser => {
                            modify(crate::render::wave_geometry::WaveColor::STOCK_LASER)
                        }
                        WaveBlend::Native => operation,
                        WaveBlend::AresDisabled if sonic => operation,
                        WaveBlend::AresDisabled => return,
                        WaveBlend::Ares(color) => modify(color),
                    };
                    emit(&[(pixel.point, operation)]);
                },
            )?;
            return Ok(());
        }
        SurfaceDraw::Point(point) => {
            let screen = point.screen.to_array();
            // The shader admits, modulates and packs it by the live A (`point_word`).
            emit(&[(
                screen,
                Operation {
                    // Keep the signed candidate intact across the scalar ABI.
                    z: point.candidate_z as u32,
                    strength: point.rgb[0],
                    destination_weight: point.rgb[1],
                    source_x: point.rgb[2],
                    a_sample: screen,
                    mode: 6,
                    ..Default::default()
                },
            )]);
            return Ok(());
        }
        SurfaceDraw::Ellipse {
            center,
            radius,
            word,
        } => {
            ellipse(center, radius, viewport.clip, |point| {
                emit(&[(
                    point,
                    Operation {
                        rgb: u32::from(word),
                        mode: 4,
                        ..Default::default()
                    },
                )]);
            });
            return Ok(());
        }
        SurfaceDraw::Line(line) => line,
    };
    if let SurfaceLineBlend::Antialiased { rgb, intensity } = line.blend {
        // Selected456DD8 always passes equal -500 adjustments. Other native
        // parameter branches remain explicit residuals until a caller ports them.
        assert_eq!(line.z_adjust[0], line.z_adjust[1]);
        let zoomed_out = viewport.zoom < ZOOM_OUT_SNAP_MAX;
        let (full_src_w, full_dst_w) = if zoomed_out {
            crate::render::surface_line::full_intensity_weights(intensity)
        } else {
            (0, 0)
        };
        antialiased_line(
            line.from,
            line.to,
            line.z_adjust[0],
            intensity,
            viewport.clip,
            logical_size,
            viewport.z_origin_y,
            |pair| {
                // Both stores read the primary's A, and skip together on 0.
                let sample = pair[0].primary;
                // A pair must use the SAME primary depth sample. Sample the
                // logical primary's center after presentation zoom, never the
                // secondary output's depth. Native parity is zoom1.
                let gate = target_sample(pair[0].primary);
                if zoomed_out {
                    // When zoomed out, collapse the 2-pixel AA pair onto a
                    // single mode-3 primary blend so rays stay symmetric and
                    // continuous without cross-pixel mode-5 dependency flushes
                    // or horizontal ray erasure.
                    emit(&[(
                        pair[0].point,
                        Operation {
                            z: u32::from(pair[0].z),
                            strength: full_src_w,
                            rgb: packed_rgb(rgb),
                            a_sample: sample,
                            mode: 3,
                            destination_weight: full_dst_w,
                            gate_x: gate[0],
                            gate_y: gate[1],
                            source_x: 0,
                            source_y: 0,
                        },
                    )]);
                    return;
                }
                let operations = pair.map(|pixel| {
                    let source = target_sample(pixel.destination_source);
                    (
                        pixel.point,
                        Operation {
                            z: u32::from(pixel.z),
                            strength: pixel.source_weight,
                            rgb: packed_rgb(rgb),
                            a_sample: sample,
                            mode: if pixel.destination_source == pixel.point {
                                3
                            } else {
                                5
                            },
                            destination_weight: pixel.destination_weight,
                            gate_x: gate[0],
                            gate_y: gate[1],
                            source_x: source[0],
                            source_y: source[1],
                        },
                    )
                });
                emit(&operations);
            },
        );
        return Ok(());
    }
    let (rgb, mode, strength) = match line.blend {
        SurfaceLineBlend::Mix { rgb, strength } => (packed_rgb(rgb), 0, strength),
        SurfaceLineBlend::Brighten { amount } => (0, 8, amount),
        SurfaceLineBlend::Add(rgb) => (packed_rgb(rgb), 1, 0),
        SurfaceLineBlend::Replace(word) => (u32::from(word), 2, 0),
        SurfaceLineBlend::Antialiased { .. } => unreachable!(),
    };
    let emit_pixel = |pixel: crate::render::surface_line::LinePixel| {
        //4BDF00 advances A only with Y; packed4BFD30 advances both axes.
        let sample = if mode == 1 {
            [pixel.clipped_start_x, pixel.point[1]]
        } else {
            pixel.point
        };
        emit(&[(
            pixel.point,
            Operation {
                z: u32::from(pixel.z),
                rgb,
                strength,
                a_sample: sample,
                mode,
                ..Default::default()
            },
        )]);
    };
    if mode == 0 {
        rasterize(
            ProjectedLine {
                from: line.from,
                to: line.to,
                z_adjust: line.z_adjust,
                strength,
            },
            viewport.clip,
            viewport.z_origin_y,
            emit_pixel,
        );
    } else {
        rasterize_z_clipped(
            line.from,
            line.to,
            line.z_adjust,
            viewport.clip,
            viewport.z_origin_y,
            emit_pixel,
        );
    }
    Ok(())
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PixelInstance {
    rect: [f32; 4],
    span: [u32; 2],
}
/// Ordered operations: a storage buffer, or on the WebGL2 fallback a data
/// texture holding the same words (see `render::webgl`).
enum OperationStore {
    Buffer(wgpu::Buffer),
    Table(wgpu::Texture),
}

const OPERATION_WORDS: usize = std::mem::size_of::<Operation>() / 4;

/// Operations one upload can bind.
fn operation_limit(device: &wgpu::Device) -> usize {
    if crate::render::gpu::webgl_fallback(device) {
        crate::render::webgl::table_capacity(device) / OPERATION_WORDS
    } else {
        // wgpu 30 reports this limit as u64; 32-bit hosts clamp instead of
        // truncating a binding size they cannot address anyway.
        usize::try_from(device.limits().max_storage_buffer_binding_size).unwrap_or(usize::MAX)
            / std::mem::size_of::<Operation>()
    }
}

pub(super) fn shader_source(webgl: bool) -> String {
    let source = format!(
        "{}\n{}",
        crate::render::tactical_shader::A_SOURCE,
        include_str!("terrain_surface_lines.wgsl")
    );
    if !webgl {
        return crate::render::tactical_shader::source(&source);
    }
    let source = crate::render::webgl::patch(
        &source,
        "@group(1) @binding(0) var<storage, read> operations: array<Operation>;",
        "@group(1) @binding(0) var operation_table: texture_2d<u32>;
fn operation_word(index: u32) -> u32 {
    return textureLoad(operation_table, fallback_table_texel(index), 0).r;
}
fn operation_at(index: u32) -> Operation {
    let base = index * 11u;
    return Operation(operation_word(base), bitcast<i32>(operation_word(base + 1u)),
        operation_word(base + 2u), bitcast<i32>(operation_word(base + 3u)),
        bitcast<i32>(operation_word(base + 4u)), operation_word(base + 5u),
        bitcast<i32>(operation_word(base + 6u)), bitcast<i32>(operation_word(base + 7u)),
        bitcast<i32>(operation_word(base + 8u)), bitcast<i32>(operation_word(base + 9u)),
        bitcast<i32>(operation_word(base + 10u)));
}",
    );
    // GLSL ES 3.00 has no integer mix(), naga's lowering of vector select.
    let source = crate::render::webgl::patch(
        &source,
        "lit += select(vec3i(excess), vec3i(0), full);",
        "lit += vec3i(excess) * vec3i(!full);",
    );
    crate::render::tactical_shader::source(&format!(
        "{}\n{}",
        crate::render::webgl::TABLE_WGSL,
        crate::render::webgl::index_calls(&source, "operations", "operation_at")
    ))
}

struct Prepared {
    operations: OperationStore,
    instances: wgpu::Buffer,
    binding: wgpu::BindGroup,
    operation_capacity: usize,
    instance_capacity: usize,
    count: u32,
    scissor: [u32; 4],
    /// The rectangles the snapshot copies ([`SnapshotCover::snapshot_rects`]).
    snapshot: Vec<[u32; 4]>,
}

/// Edge of the square tiles a surface-line snapshot copies, in target pixels.
const SNAPSHOT_TILE: u32 = 32;

/// The target pixels a batch's blends read from the snapshot (`fs_main`'s
/// `old_words` and `old_depth` loads): each output pixel, and the gate and
/// source pixels its stores test or copy. Their bounds scissor the blends.
/// The snapshot copies only the tiles of those bounds that hold such a
/// pixel, so effects far apart do not copy the picture between them; every
/// other reader of the snapshot copies its own pixels first.
#[derive(Default)]
struct SnapshotCover {
    size: [u32; 2],
    columns: u32,
    /// Left, top, right and bottom, before clipping to the target.
    bounds: [u32; 4],
    tiles: Vec<u64>,
}

impl SnapshotCover {
    fn reset(&mut self, size: [u32; 2]) {
        self.size = size;
        self.columns = size[0].div_ceil(SNAPSHOT_TILE);
        self.bounds = [size[0], size[1], 0, 0];
        let tiles = self.columns as usize * size[1].div_ceil(SNAPSHOT_TILE) as usize;
        self.tiles.clear();
        self.tiles.resize(tiles.div_ceil(64), 0);
    }

    /// Add the target pixels `left..right` by `top..bottom`.
    fn add(&mut self, left: u32, top: u32, right: u32, bottom: u32) {
        let [l, t, r, b] = &mut self.bounds;
        *l = (*l).min(left);
        *t = (*t).min(top);
        *r = (*r).max(right);
        *b = (*b).max(bottom);
        let (right, bottom) = (right.min(self.size[0]), bottom.min(self.size[1]));
        if left >= right || top >= bottom {
            return;
        }
        for row in top / SNAPSHOT_TILE..=(bottom - 1) / SNAPSHOT_TILE {
            for column in left / SNAPSHOT_TILE..=(right - 1) / SNAPSHOT_TILE {
                let tile = (row * self.columns + column) as usize;
                self.tiles[tile / 64] |= 1 << (tile % 64);
            }
        }
    }

    /// The blends' scissor: the bounds, clipped to the target.
    fn scissor(&self) -> [u32; 4] {
        let [left, top, right, bottom] = self.bounds;
        let (right, bottom) = (right.min(self.size[0]), bottom.min(self.size[1]));
        [
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        ]
    }

    /// One rectangle per run of read tiles in a tile row, within the scissor.
    fn snapshot_rects(&self, rects: &mut Vec<[u32; 4]>) {
        rects.clear();
        let [x, y, width, height] = self.scissor();
        if width == 0 || height == 0 {
            return;
        }
        let read = |row: u32, column: u32| {
            let tile = (row * self.columns + column) as usize;
            self.tiles[tile / 64] & (1 << (tile % 64)) != 0
        };
        let (last_row, last_column) = (
            (y + height - 1) / SNAPSHOT_TILE,
            (x + width - 1) / SNAPSHOT_TILE,
        );
        for row in y / SNAPSHOT_TILE..=last_row {
            let mut column = x / SNAPSHOT_TILE;
            while column <= last_column {
                if !read(row, column) {
                    column += 1;
                    continue;
                }
                let first = column;
                while column <= last_column && read(row, column) {
                    column += 1;
                }
                let left = (first * SNAPSHOT_TILE).max(x);
                let top = (row * SNAPSHOT_TILE).max(y);
                let right = (column * SNAPSHOT_TILE).min(x + width);
                let bottom = ((row + 1) * SNAPSHOT_TILE).min(y + height);
                rects.push([left, top, right - left, bottom - top]);
            }
        }
    }
}

pub(super) struct SurfaceLineGpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Group 2: the tactical A source the A-gated stores read.
    a_layout: wgpu::BindGroupLayout,
    /// The neutral source (127 everywhere), bound without a live plane.
    neutral_a: (wgpu::TextureView, wgpu::Buffer),
    a_binding: wgpu::BindGroup,
    /// The live plane `a_binding` holds; `None` for the neutral source.
    bound_a_view: Option<wgpu::TextureView>,
    batches: Vec<Prepared>,
    active: usize,
    #[cfg(any(test, feature = "test-support"))]
    test_operation_limit: Option<usize>,
    work: Vec<([i32; 2], Operation)>,
    /// Derived solely from work's output points; clear on every upload,
    ///prepare and begin. Bounds cross-pixel dependencies, not display state.
    /// Membership only: every operation of a frame with rays or antialiased
    /// lines passes through it.
    written: crate::util::lookup_hash::LookupSet<[i32; 2]>,
    operations: Vec<Operation>,
    instances: Vec<PixelInstance>,
    cover: SnapshotCover,
    /// Target-pixel shift aligning floored logical line coordinates with the
    /// zoomed world camera's sub-world-pixel offset (may be fractional at
    /// fractional zoom when floored and rounded camera origins differ). Zero
    /// at zoom <= 1.
    subpixel_offset: [f32; 2],
}

fn a_binding(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    (view, uniform): (&wgpu::TextureView, &wgpu::Buffer),
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Surface line tactical A"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ],
    })
}

/// Slack below 100% zoom so wheel notches returning near 1.0 stay on the exact
/// 1x surface-line path (matching the world shader exactness threshold).
const ZOOM_OUT_SNAP_MAX: f32 = 1.0 - 1e-4;

/// Map a logical surface-line pixel to its covering target screen pixel when
/// zoomed out (`zoom < ZOOM_OUT_SNAP_MAX`), matching `raster_draw`'s `target_sample`.
fn zoomed_out_target_pixel(point: [i32; 2], zoom: f32, subpixel_offset: [f32; 2]) -> [i32; 2] {
    [
        ((point[0] as f32 + 0.5) * zoom + subpixel_offset[0]).floor() as i32,
        ((point[1] as f32 + 0.5) * zoom + subpixel_offset[1]).floor() as i32,
    ]
}

impl SurfaceLineGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        snapshot: &wgpu::BindGroupLayout,
    ) -> Self {
        let a_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Surface line tactical A"),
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
        });
        let neutral_a = crate::render::shroud_buffer::neutral_gpu_source(device, queue);
        let a_binding = a_binding(device, &a_layout, (&neutral_a.0, &neutral_a.1));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Surface line ordered pixel operations"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: if crate::render::gpu::webgl_fallback(device) {
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    }
                } else {
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    }
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Original surface line RGB565 operations"),
            source: wgpu::ShaderSource::Wgsl(
                shader_source(crate::render::gpu::webgl_fallback(device)).into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Surface line shared snapshot layout"),
            bind_group_layouts: &[Some(snapshot), Some(&layout), Some(&a_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0=>Float32x4,1=>Uint32x2];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Surface line ordered destination resolution"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<PixelInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            a_layout,
            neutral_a,
            a_binding,
            bound_a_view: None,
            batches: Vec::new(),
            active: 0,
            #[cfg(any(test, feature = "test-support"))]
            test_operation_limit: None,
            work: Vec::new(),
            written: Default::default(),
            operations: Vec::new(),
            instances: Vec::new(),
            cover: SnapshotCover::default(),
            subpixel_offset: [0.0; 2],
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, zoom: f32, size: [u32; 2]) {
        if self.work.is_empty() {
            return;
        }
        // When zoomed out (`zoom < 1.0`), a `zoom`-sized quad can miss screen
        // pixel centers and break 1-px selection brackets, lasers, and trails
        // into sparse specks. Snap operations to their covering 1x1 target
        // screen pixel and group by target pixel so lines stay continuous and
        // overlapping draws composite in order.
        let zoomed_out = zoom < ZOOM_OUT_SNAP_MAX;
        if zoomed_out {
            let sub = self.subpixel_offset;
            let max_x = size[0] as i32;
            let max_y = size[1] as i32;
            self.work.retain_mut(|(point, _)| {
                let px = zoomed_out_target_pixel(*point, zoom, sub);
                *point = px;
                px[0] >= 0 && px[1] >= 0 && px[0] < max_x && px[1] < max_y
            });
            if self.work.is_empty() {
                self.written.clear();
                return;
            }
        }
        // Stable sort is a dependency grouping, never a reordering at a pixel.
        // Only the staged chunk is sorted and written here: batches before this
        // one keep their own buffers, so repeated calls across a wave pile-on
        // stay linear in the frame's total operations.
        self.work.sort_by_key(|(point, _)| (point[1], point[0]));
        self.operations.clear();
        self.instances.clear();
        self.cover.reset(size);
        let mut start = 0;
        while start < self.work.len() {
            let point = self.work[start].0;
            let mut end = start + 1;
            while end < self.work.len() && self.work[end].0 == point {
                end += 1;
            }
            let op_start = self.operations.len() as u32;
            self.operations
                .extend(self.work[start..end].iter().map(|(_, op)| *op));
            if zoomed_out {
                let x = point[0] as f32;
                let y = point[1] as f32;
                self.instances.push(PixelInstance {
                    rect: [
                        x / size[0] as f32 * 2.0 - 1.0,
                        1.0 - y / size[1] as f32 * 2.0,
                        2.0 / size[0] as f32,
                        -2.0 / size[1] as f32,
                    ],
                    span: [op_start, (end - start) as u32],
                });
                let ux = point[0] as u32;
                let uy = point[1] as u32;
                self.cover.add(ux, uy, ux + 1, uy + 1);
            } else {
                let x = point[0] as f32 * zoom + self.subpixel_offset[0];
                let y = point[1] as f32 * zoom + self.subpixel_offset[1];
                self.instances.push(PixelInstance {
                    rect: [
                        x / size[0] as f32 * 2.0 - 1.0,
                        1.0 - y / size[1] as f32 * 2.0,
                        zoom / size[0] as f32 * 2.0,
                        -zoom / size[1] as f32 * 2.0,
                    ],
                    span: [op_start, (end - start) as u32],
                });
                self.cover.add(
                    x.floor().max(0.) as u32,
                    y.floor().max(0.) as u32,
                    (x + zoom).ceil().max(0.) as u32,
                    (y + zoom).ceil().max(0.) as u32,
                );
            }
            let pixel = |x: i32, y: i32| {
                [
                    x.max(0) as u32,
                    y.max(0) as u32,
                    x.saturating_add(1).max(0) as u32,
                    y.saturating_add(1).max(0) as u32,
                ]
            };
            // Snapshot the shared primary gate as well as output coverage.
            //Cross-source pairs remain atomic across every chunk boundary.
            for (_, operation) in &self.work[start..end] {
                if operation.mode == 3 || operation.mode == 5 {
                    let [l, t, r, b] = pixel(operation.gate_x, operation.gate_y);
                    self.cover.add(l, t, r, b);
                }
                // 7601FB reads a displaced old word, which can lie outside
                // this chunk's output rect: snapshot its actual address, not
                // an invented clamped neighbor or stale scratch word. The
                // X-major pair (mode 5) reads the other OLD destination.
                if matches!(operation.mode, 5 | 7 | 9 | 11) {
                    let [l, t, r, b] = pixel(operation.source_x, operation.source_y);
                    self.cover.add(l, t, r, b);
                }
            }
            start = end;
        }
        let index = self.active;
        let op_capacity = self.operations.len().next_power_of_two();
        let instance_capacity = self.instances.len().next_power_of_two();
        let limit = operation_limit(device);
        if self.batches.get(index).is_none_or(|b| {
            b.operation_capacity < self.operations.len()
                || b.instance_capacity < self.instances.len()
        }) {
            let op_capacity = op_capacity.min(limit);
            let operations = if crate::render::gpu::webgl_fallback(device) {
                OperationStore::Table(crate::render::webgl::empty_table(
                    device,
                    "Surface line ordered operations",
                    wgpu::TextureFormat::R32Uint,
                    op_capacity * OPERATION_WORDS,
                ))
            } else {
                OperationStore::Buffer(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Surface line ordered operations"),
                    size: (op_capacity * std::mem::size_of::<Operation>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }))
            };
            let table_view = match &operations {
                OperationStore::Table(texture) => Some(texture.create_view(&Default::default())),
                OperationStore::Buffer(_) => None,
            };
            let instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Surface line touched pixels"),
                size: (instance_capacity * std::mem::size_of::<PixelInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Surface line pixel operation binding"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: match (&operations, &table_view) {
                        (OperationStore::Buffer(buffer), _) => buffer.as_entire_binding(),
                        (OperationStore::Table(_), Some(view)) => {
                            wgpu::BindingResource::TextureView(view)
                        }
                        (OperationStore::Table(_), None) => unreachable!("table view created"),
                    },
                }],
            });
            let prepared = Prepared {
                operations,
                instances,
                binding,
                operation_capacity: op_capacity,
                instance_capacity,
                count: 0,
                scissor: [0; 4],
                snapshot: Vec::new(),
            };
            if index == self.batches.len() {
                self.batches.push(prepared);
            } else {
                self.batches[index] = prepared;
            }
        }
        let batch = &mut self.batches[index];
        match &batch.operations {
            OperationStore::Buffer(buffer) => {
                queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.operations))
            }
            OperationStore::Table(texture) => crate::render::webgl::write_table(
                queue,
                texture,
                bytemuck::cast_slice(&self.operations),
            ),
        }
        queue.write_buffer(&batch.instances, 0, bytemuck::cast_slice(&self.instances));
        batch.count = self.instances.len() as u32;
        batch.scissor = self.cover.scissor();
        self.cover.snapshot_rects(&mut batch.snapshot);
        self.active += 1;
        self.work.clear();
        self.written.clear();
    }
}

impl TerrainDrawRenderer {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_surface_line_operation_limit(&mut self, limit: Option<usize>) {
        self.surface_lines.test_operation_limit = limit;
    }

    /// Bind the A plane later surface-line draws read, or the neutral 127
    /// without one (sandbox, no world). Cached by the plane's view, which
    /// stays the same until a resize.
    pub fn bind_surface_line_a(
        &mut self,
        device: &wgpu::Device,
        source: Option<&crate::render::shroud_buffer::ShroudBuffer>,
    ) {
        let lines = &mut self.surface_lines;
        let source = source.map(|source| source.gpu_source());
        if lines.bound_a_view.as_ref() == source.map(|(view, _)| view) {
            return;
        }
        let neutral = (&lines.neutral_a.0, &lines.neutral_a.1);
        lines.a_binding = a_binding(device, &lines.a_layout, source.unwrap_or(neutral));
        lines.bound_a_view = source.map(|(view, _)| view.clone());
    }

    /// Bind an A plane of `size` logical pixels holding `a` at each, for
    /// tests that drive surface lines without a world.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_surface_line_a_fixture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        mut a: impl FnMut([i32; 2]) -> u16,
    ) {
        let pixels: Vec<u8> = (0..size[1] as i32)
            .flat_map(|y| (0..size[0] as i32).map(move |x| [x, y]))
            .map(|point| u8::try_from(a(point)).expect("A is one byte"))
            .collect();
        let source = crate::render::shroud_buffer::ShroudBuffer::fixture(
            device, queue, size, [0.0; 2], &pixels,
        );
        self.bind_surface_line_a(device, Some(&source));
    }

    /// Recycle the derived upload ranges before preparing this composite.
    pub fn begin_surface_lines(&mut self) {
        self.surface_lines.active = 0;
        self.surface_lines.work.clear();
        self.surface_lines.written.clear();
        self.surface_lines.subpixel_offset = [0.0; 2];
    }

    /// Set the target-pixel shift applied to surface-line quads and their
    /// target-pixel depth/source samples for this composite (may be fractional
    /// at fractional zoom when aligning floored and rounded camera origins).
    pub fn set_surface_line_subpixel_offset(&mut self, offset: [f32; 2]) {
        self.surface_lines.subpixel_offset = offset;
    }

    /// Prepare only actual raster operations; empty frames allocate/upload nothing.
    /// Native exactness is zoom1. Other zooms expand the same logical pixels.
    pub fn prepare_surface_lines(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lasers: impl IntoIterator<Item = crate::render::laser::LaserDraw>,
        draws: impl Iterator<Item = SurfaceDraw> + Clone,
        segments: &[LineTrailSegment],
        post_trail_draws: &[SurfaceDraw],
        radials: &[crate::render::radial_indicator::RadialIndicatorDraw],
        viewport: SurfaceLineViewport,
        mut high_detail: impl FnMut(crate::render::laser::LaserDrawColor) -> bool,
    ) -> SurfaceLineBatch {
        let start = self.surface_lines.active;
        self.surface_lines.work.clear();
        self.surface_lines.written.clear();
        let Some(targets) = &self.targets else {
            return SurfaceLineBatch::default();
        };
        let size = [targets.source_color.width(), targets.source_color.height()];
        let limit = operation_limit(device).min(1_048_576);
        assert!(limit >= 2, "the native pair must fit one storage binding");
        #[cfg(any(test, feature = "test-support"))]
        let limit = self
            .surface_lines
            .test_operation_limit
            .unwrap_or(limit)
            .clamp(1, limit);
        let zoomed_out = viewport.zoom < ZOOM_OUT_SNAP_MAX;
        // Only4BC750 pairs can read a neighboring output. Ordinary object
        // extras and Laser/EBolt/Trail calls need no prior-write index. When
        // zoomed out, AA pairs collapse to mode-3 stores so no cross-pixel
        // mode-5 dependency exists.
        let track_dependencies = !zoomed_out
            && (radials.iter().any(|draw| draw.rays)
                || draws
                    .clone()
                    .chain(post_trail_draws.iter().copied())
                    .any(|draw| {
                        matches!(
                            draw,
                            SurfaceDraw::Line(SurfaceLine {
                                blend: SurfaceLineBlend::Antialiased { .. },
                                ..
                            })
                        )
                    }));
        // Tactical6D4669..6D4673 draws LaserDraw, EBolt, then LineTrail.
        // They read the same immutable Z and completed destination. Laser
        // colors and Bolt subdivision consumed Main for this composite;
        // rasterization, upload chunks and readback cannot request more draws.
        let store = |gpu: &mut SurfaceLineGpu, operations: &[([i32; 2], Operation)]| {
            //4BD646/68F read BOTH old words before4BD85B/8C0 write either.
            //A cross-source pair cannot read another operation's in-chunk
            //result. Flush only its prior-write dependency or the size limit;
            //all independent pairs/ordinary operations share the upload.
            let dependency = track_dependencies
                && operations
                    .iter()
                    .any(|(point, op)| op.mode == 5 && gpu.written.contains(point));
            if dependency || gpu.work.len() + operations.len() > limit.max(operations.len()) {
                gpu.upload(device, queue, viewport.zoom, size);
            }
            for &(point, operation) in operations {
                gpu.work.push((point, operation));
                if track_dependencies {
                    gpu.written.insert(point);
                }
            }
        };
        let prepare_draw = |gpu: &mut SurfaceLineGpu, draw: SurfaceDraw| {
            let wave = matches!(draw, SurfaceDraw::Wave(_));
            if wave {
                // Even adjacent coalesced Surface bodies need the preceding
                //Wave/object's completed destination, never a frame snapshot.
                //Each Wave therefore lands in its own batch:75FA90/7602E0 read
                //displaced words from the live destination, so a wave must
                //observe every earlier draw's completed output (a later wave
                //must observe this one) and later readers must not share this
                //batch. upload() sorts and writes only the work staged since
                //the last upload, so the per-frame cost stays linear in total
                //operations: one upload and one snapshot/blend pass per wave.
                gpu.upload(device, queue, viewport.zoom, size);
            }
            let first = gpu.active;
            let subpixel_offset = gpu.subpixel_offset;
            // When zoomed out, consecutive walked pixels of a cumulative-blend
            // draw (`Mix`/`Add`/`Antialiased`/`Brighten`) collapse onto one
            // screen pixel; hold the nearest-Z op per pixel so beams/rays stay
            // continuous without over-brightening or Z-edge dropouts.
            let mut pending_cumulative: Option<([i32; 2], [i32; 2], Operation)> = None;
            if let Err(error) =
                raster_draw(draw, viewport, size, subpixel_offset, &mut |operations| {
                    if zoomed_out {
                        if operations.len() == 1 && matches!(operations[0].1.mode, 0 | 1 | 3 | 8) {
                            let (point, op) = operations[0];
                            let px = zoomed_out_target_pixel(point, viewport.zoom, subpixel_offset);
                            if let Some((prev_px, ref mut prev_pt, ref mut prev_op)) =
                                pending_cumulative
                            {
                                if prev_px == px && prev_op.mode == op.mode {
                                    if op.z < prev_op.z {
                                        *prev_pt = point;
                                        *prev_op = op;
                                    }
                                    return;
                                }
                                let flushed = (*prev_pt, *prev_op);
                                pending_cumulative = Some((px, point, op));
                                store(gpu, &[flushed]);
                                return;
                            }
                            pending_cumulative = Some((px, point, op));
                            return;
                        }
                        if let Some((_, prev_pt, prev_op)) = pending_cumulative.take() {
                            store(gpu, &[(prev_pt, prev_op)]);
                        }
                    }
                    store(gpu, operations)
                })
            {
                // Roll back this whole Wave, including any size-driven
                //uploads. Unsupported raw native memory domains are an
                //explicit residual, not a clamp, partial beam or game crash.
                gpu.active = first;
                gpu.work.clear();
                gpu.written.clear();
                log::warn!("Wave unsupported native raster domain {error:?}: {draw:?}");
            } else if let Some((_, prev_pt, prev_op)) = pending_cumulative.take() {
                store(gpu, &[(prev_pt, prev_op)]);
            }
            if wave {
                // Native traversal is retained before size-driven chunks.
                //Self/future-only reads cannot observe an earlier same-Wave
                //write even when a chunk starts a fresh snapshot.
                gpu.upload(device, queue, viewport.zoom, size);
            }
        };
        let mut laser_dedup_index: crate::util::lookup_hash::LookupMap<[i32; 2], usize> =
            Default::default();
        let mut laser_dedup_ops: Vec<([i32; 2], Operation)> = Vec::new();
        for laser in lasers {
            if laser.duration > 0 {
                if zoomed_out {
                    laser_dedup_index.clear();
                    laser_dedup_ops.clear();
                    let subpixel_offset = self.surface_lines.subpixel_offset;
                    laser.lines(viewport.camera, high_detail(laser.color), |line| {
                        if matches!(line.blend, SurfaceLineBlend::Add(_)) {
                            let _ = raster_draw(
                                SurfaceDraw::Line(line),
                                viewport,
                                size,
                                subpixel_offset,
                                &mut |operations| {
                                    for &(point, op) in operations {
                                        let px = zoomed_out_target_pixel(
                                            point,
                                            viewport.zoom,
                                            subpixel_offset,
                                        );
                                        if let Some(&idx) = laser_dedup_index.get(&px) {
                                            let cur = laser_dedup_ops[idx].1;
                                            let new_key =
                                                (packed_rgb_sum(op.rgb), std::cmp::Reverse(op.z));
                                            let cur_key =
                                                (packed_rgb_sum(cur.rgb), std::cmp::Reverse(cur.z));
                                            if new_key > cur_key {
                                                laser_dedup_ops[idx] = (point, op);
                                            }
                                        } else {
                                            let idx = laser_dedup_ops.len();
                                            laser_dedup_ops.push((point, op));
                                            laser_dedup_index.insert(px, idx);
                                        }
                                    }
                                },
                            );
                        } else {
                            prepare_draw(&mut self.surface_lines, SurfaceDraw::Line(line));
                        }
                    });
                    for &(point, op) in &laser_dedup_ops {
                        store(&mut self.surface_lines, &[(point, op)]);
                    }
                } else {
                    laser.lines(viewport.camera, high_detail(laser.color), |line| {
                        prepare_draw(&mut self.surface_lines, SurfaceDraw::Line(line));
                    });
                }
            }
        }
        for draw in draws {
            prepare_draw(&mut self.surface_lines, draw);
        }
        if zoomed_out {
            let subpixel_offset = self.surface_lines.subpixel_offset;
            let mut pending_trail: Option<([i32; 2], [i32; 2], Operation)> = None;
            for &segment in segments {
                let line = segment.project(viewport.camera);
                let _ = raster_draw(
                    SurfaceDraw::Line(SurfaceLine {
                        from: line.from,
                        to: line.to,
                        z_adjust: line.z_adjust,
                        blend: SurfaceLineBlend::Mix {
                            rgb: segment.color,
                            strength: line.strength,
                        },
                    }),
                    viewport,
                    size,
                    subpixel_offset,
                    &mut |operations| {
                        for &(point, op) in operations {
                            let px = zoomed_out_target_pixel(point, viewport.zoom, subpixel_offset);
                            if let Some((prev_px, ref mut prev_pt, ref mut prev_op)) = pending_trail
                            {
                                if prev_px == px && prev_op.rgb == op.rgb && prev_op.mode == op.mode
                                {
                                    if (op.strength, std::cmp::Reverse(op.z))
                                        > (prev_op.strength, std::cmp::Reverse(prev_op.z))
                                    {
                                        *prev_pt = point;
                                        *prev_op = op;
                                    }
                                    continue;
                                }
                                let flushed = (*prev_pt, *prev_op);
                                pending_trail = Some((px, point, op));
                                store(&mut self.surface_lines, &[flushed]);
                                continue;
                            }
                            pending_trail = Some((px, point, op));
                        }
                    },
                );
            }
            if let Some((_, prev_pt, prev_op)) = pending_trail {
                store(&mut self.surface_lines, &[(prev_pt, prev_op)]);
            }
        } else {
            for &segment in segments {
                let line = segment.project(viewport.camera);
                prepare_draw(
                    &mut self.surface_lines,
                    SurfaceDraw::Line(SurfaceLine {
                        from: line.from,
                        to: line.to,
                        z_adjust: line.z_adjust,
                        blend: SurfaceLineBlend::Mix {
                            rgb: segment.color,
                            strength: line.strength,
                        },
                    }),
                );
            }
        }
        //Tactical6D4678 draws RadBeam after trails and before selected radials.
        for &draw in post_trail_draws {
            prepare_draw(&mut self.surface_lines, draw);
        }
        //Tactical6D467F follows Laser/EBolt/LineTrail/RadBeam, before the bandbox,
        //second rally and selected Foot action. Keep each object's ellipse/ray
        //stores interleaved in CurrentObjects encounter order.
        for &radial in radials {
            radial.draws(viewport.clip, |draw| {
                prepare_draw(&mut self.surface_lines, draw)
            });
        }
        self.surface_lines
            .upload(device, queue, viewport.zoom, size);
        SurfaceLineBatch {
            start,
            end: self.surface_lines.active,
        }
    }

    /// Every target pixel one prepared range reads or writes: the union of
    /// its chunks' scissors, which hold each output pixel and the gate and
    /// displaced-source pixels its snapshot covers. `None` when it draws no
    /// pixel.
    pub fn surface_line_footprint(&self, range: SurfaceLineBatch) -> Option<[u32; 4]> {
        self.surface_lines.batches[range.start..range.end]
            .iter()
            .map(|chunk| chunk.scissor)
            .filter(|&[_, _, width, height]| width != 0 && height != 0)
            .reduce(super::packed::union)
    }

    /// Replay these ranges at their native phase: line stores consume the
    /// current destination and perform their own ABuffer multiplication,
    /// reading the A plane [`Self::bind_surface_line_a`] bound.
    /// Reuses the SAME snapshot and live depth as ordinary tactical drawing.
    ///
    /// Chunk k of every range shares the k-th snapshot/blend pass pair, so
    /// each chunk still observes its own range's earlier chunks. Ranges drawn
    /// together must have pairwise disjoint [`Self::surface_line_footprint`]s:
    /// none may read another's output in the same pair.
    pub fn draw_surface_lines(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        ranges: &[SurfaceLineBatch],
    ) {
        if self.targets.is_none() {
            return;
        }
        let mut longest = 0;
        for range in ranges {
            assert!(range.end <= self.surface_lines.active);
            longest = longest.max(range.end - range.start);
        }
        let target_size = self.target_size();
        for chunk in 0..longest {
            let Some([x, y, w, h]) = ranges
                .iter()
                .filter_map(|range| self.surface_lines.batches[range.start..range.end].get(chunk))
                .filter(|c| c.scissor[2] != 0 && c.scissor[3] != 0)
                .map(|c| c.scissor)
                .reduce(super::packed::union)
            else {
                continue;
            };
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
            self.rect_scratch.clear();
            for range in ranges {
                if let Some(c) = self.surface_lines.batches[range.start..range.end]
                    .get(chunk)
                    .filter(|c| c.scissor[2] != 0 && c.scissor[3] != 0)
                {
                    self.rect_scratch.extend(
                        c.snapshot
                            .iter()
                            .map(|&rect| super::pixel_rect_ndc(rect, target_size)),
                    );
                }
            }
            let (rect_chunk, rect_range) = self.rects.push(&self.rect_scratch);
            let targets = self
                .targets
                .as_ref()
                .expect("surface line draw after prepare");
            let chunks = &self.surface_lines.batches;
            let drawn = || {
                ranges
                    .iter()
                    .filter_map(move |range| chunks[range.start..range.end].get(chunk))
                    .filter(|c| c.scissor[2] != 0 && c.scissor[3] != 0)
            };
            if !rect_range.is_empty() {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Surface line shared color/Z snapshot"),
                    color_attachments: &[attachment(&targets.words), attachment(&targets.depth)],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(self.tactical_snapshot_pipeline());
                pass.set_bind_group(0, &targets.source, &[]);
                pass.set_vertex_buffer(0, self.rects.buffer(rect_chunk).slice(..));
                pass.draw(0..6, rect_range.clone());
            }
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Surface line original ordered blends"),
                    color_attachments: &[attachment(color)],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                // Each touched-pixel quad lies inside its own chunk's scissor.
                pass.set_scissor_rect(x, y, w, h);
                pass.set_pipeline(&self.surface_lines.pipeline);
                pass.set_bind_group(0, &targets.snapshot, &[]);
                pass.set_bind_group(2, &self.surface_lines.a_binding, &[]);
                for chunk in drawn() {
                    pass.set_bind_group(1, &chunk.binding, &[]);
                    pass.set_vertex_buffer(0, chunk.instances.slice(..));
                    pass.draw(0..6, 0..chunk.count);
                }
            }
            self.submission
                .note_closed_passes(encoder, 1 + usize::from(!rect_range.is_empty()));
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "line_trail_gpu_tests.rs"]
mod tests;

#[cfg(all(test, tests_render_s_z))]
#[path = "electric_bolt_tests.rs"]
mod electric_bolt_tests;

#[cfg(all(test, tests_render_s_z))]
#[path = "radiation_beam_gpu_tests.rs"]
mod radiation_beam_tests;

#[cfg(all(test, tests_render_s_z))]
#[path = "radial_indicator_gpu_tests.rs"]
mod radial_indicator_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "welding_gpu_tests.rs"]
pub mod welding_tests;

#[cfg(all(test, tests_render_s_z))]
#[path = "spotlight_tests.rs"]
mod spotlight_tests;
