//! Single-pass windowed replay for non-warping, non-Z-writing translucent SHPs.
//!
//! VERA scheduling only; preserves native Convert490E50 RGB565 translucency
//! semantics (004984D0/004986D0/004988C0/004950C0/00495250/00494F20) and exact
//! retained Display order.
//!
//! Unlike multi-piece voxel units, a single non-warping, non-Z-writing SHP
//! (smoke/gas/fire particles and translucent animations) needs neither a source
//! stencil nor a depth store. Overlapping draws on the same atlas page replay
//! earlier overlapping draws inside shared 128-slot windows from one snapshot
//! per wave, collapsing hundreds of per-overlap packed render passes into a few
//! snapshot + live pass pairs (with the last wave left as a [`LiveTail`]).

use super::batching::TerrainBatchStats;
use super::packed::union;
use super::{LiveTail, Tail, TerrainDrawRenderer, piece_scissor};
use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, SpriteInstance};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::uniform_windows::UniformWindows;

const TILE: u32 = 32;
/// Maximum draws per replay window (`terrain_translucent.wgsl` `records`).
/// `128 * 96 = 12,288` bytes, within WebGL2's 16 KiB uniform binding limit.
pub(super) const WINDOW: usize = 128;
/// Cap on earlier overlaps one fragment replays, bounding worst-case shader
/// work when hundreds of huge sprites stack on the same pixels.
const MAX_REPLAY: u32 = 48;
/// Tile history length; forgetting its oldest half keeps 64 recent entries so
/// active windows are not split prematurely while bounding 20k-overlap work.
const TILE_LIST: u16 = WINDOW as u16;
const END: usize = usize::MAX;

/// Frame-local translucent SHP draw command; atlas identity never alters order.
#[derive(Debug, Clone, Copy)]
pub struct TranslucentShpCommand {
    pub index: u32,
    pub render_z: RenderZPolicy,
    pub atlas_slot: usize,
}

/// Whether a single packed SHP draw can use the fast windowed translucent SHP
/// replay path instead of the general stencil-and-resolve packed compositor.
pub fn translucent_shp_eligible(instance: &SpriteInstance, render_z: RenderZPolicy) -> bool {
    use crate::render::native_z::{
        Z_GRADIENT_COMPOSITE_RECT_FLAG, Z_GRADIENT_LINEAR_SHAPE_FLAG,
        Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG, Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG,
        Z_GRADIENT_ZSHAPE_CLIP_FLAG, Z_GRADIENT_ZSHAPE_FLAG,
    };
    const PACKED_ONLY_GRADIENT_FLAGS: u32 = Z_GRADIENT_ZSHAPE_FLAG
        | Z_GRADIENT_ZSHAPE_CLIP_FLAG
        | Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG
        | Z_GRADIENT_LINEAR_SHAPE_FLAG
        | Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
        | Z_GRADIENT_COMPOSITE_RECT_FLAG;
    matches!(render_z, RenderZPolicy::ReadOnly | RenderZPolicy::None)
        && !super::packed::warps(instance, render_z)
        && instance.z_gradient & PACKED_ONLY_GRADIENT_FLAGS == 0
        && instance.draw_state.native_selector_bits() & 6 != 0
}

/// One translucent SHP draw of a wave window, matching `TranslucentRecord` in
/// `terrain_translucent.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TranslucentRecord {
    quad: [f32; 4],
    uv: [f32; 4],
    rect_packed: [u32; 2],
    view_height: f32,
    _pad: u32,
    light: [u32; 4],
    params: [u32; 4],
    earlier: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<TranslucentRecord>() == 96);

impl TranslucentRecord {
    fn new(instance: &SpriteInstance, draw: &Scheduled) -> Self {
        let [x, y] = instance.position;
        let [width, height] = instance.size;
        let [u, v] = instance.uv_origin;
        let [uv_width, uv_height] = instance.uv_size;
        let [rx, ry, rw, rh] = draw.rect;
        let selector = instance.draw_state.native_selector_bits() & 7;
        let reads_depth = u32::from(draw.draw.render_z != RenderZPolicy::None);
        Self {
            quad: [x, y, width, height],
            uv: [u, v, uv_width, uv_height],
            rect_packed: [rx | (ry << 16), rw | (rh << 16)],
            view_height: instance.draw_state.fx_params[3],
            _pad: 0,
            light: instance.palette_light.0,
            params: [
                instance.z_adjust.to_bits(),
                instance.z_gradient,
                instance.source_palette,
                selector | (reads_depth << 3),
            ],
            earlier: [
                draw.earlier as u32,
                (draw.earlier >> 32) as u32,
                (draw.earlier >> 64) as u32,
                (draw.earlier >> 96) as u32,
            ],
        }
    }
}

/// Whether `earlier`'s quad maps texels and rows unambiguously at every target
/// pixel centre so a later overlapping draw on the same atlas page can replay
/// it from their wave's shared snapshot (`terrain_translucent.wgsl`
/// `apply_replayed`).
///
/// Exact at zoom 1.0 (integer corners), or at a 1/16 zoom step in `[0.25, 8.0]`
/// where `ZOOM_BLOCK_SHIFT` (`1/64`) keeps every 1x and 2x texel edge at least
/// `1/64` target pixels away from every pixel centre. Fractional `camera_pos`
/// is admitted when the snapped vertex span still equals `instance.size`.
fn camera_supports_replay(camera: &CameraUniform) -> bool {
    let exact_zoom = camera.zoom == 1.0
        || ((0.25..=8.0).contains(&camera.zoom) && (camera.zoom * 16.0).fract() == 0.0);
    exact_zoom
        && camera
            .camera_pos
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 65_536.0)
        && camera
            .subpixel_offset
            .into_iter()
            .all(|v| v.is_finite() && v.fract() == 0.0 && v.abs() <= 65_536.0)
}

fn instance_replayable(
    camera: &CameraUniform,
    instance: &SpriteInstance,
    page: &BatchTexture,
) -> bool {
    let whole = |value: f32| value.is_finite() && value.fract() == 0.0;
    if !instance.position.into_iter().all(whole)
        || !instance
            .size
            .into_iter()
            .all(|v| whole(v) && (1.0..=16_384.0).contains(&v))
    {
        return false;
    }
    if !(0..2).all(|axis| (instance.position[axis] - camera.camera_pos[axis]).abs() <= 16_384.0) {
        return false;
    }
    let snapped_span_exact = (0..2).all(|axis| {
        let p0 = (instance.position[axis] - camera.camera_pos[axis] + 0.5).floor();
        let p1 =
            (instance.position[axis] + instance.size[axis] - camera.camera_pos[axis] + 0.5).floor();
        p1 - p0 == instance.size[axis]
    });
    if !snapped_span_exact {
        return false;
    }
    // Keep UV drift strictly below the `1 / (64 * zoom)` pixel-centre margin
    // guaranteed by `ZOOM_BLOCK_SHIFT`.
    let tol = 1.0 / (128.0 * camera.zoom.max(1.0));
    let size = [page.width as f32, page.height as f32];
    (0..2).all(|axis| {
        let origin = instance.uv_origin[axis] * size[axis];
        (instance.uv_size[axis] * size[axis] - instance.size[axis]).abs() < tol
            && (origin - origin.round()).abs() < tol
    })
}

/// Shader source for `terrain_translucent.wgsl`, sharing the native palette,
/// source-page and Z helpers with the rest of the tactical blitters.
pub(super) fn shader_source() -> String {
    crate::render::tactical_shader::sprite_source(include_str!("terrain_translucent.wgsl"))
}

#[derive(Clone, Copy, Debug)]
struct Scheduled {
    draw: TranslucentShpCommand,
    rect: [u32; 4],
    replayable: bool,
    earlier: u128,
    wave: usize,
    window: usize,
    slot: u8,
}

#[derive(Clone, Copy, Debug)]
struct Tile {
    forgotten_end: usize,
    head: usize,
    listed: u16,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            forgotten_end: 0,
            head: END,
            listed: 0,
        }
    }
}

struct Window {
    wave: usize,
    atlas_slot: usize,
    bounds: [u32; 4],
    members: Vec<usize>,
    has_replays: bool,
}

fn intersects(a: [u32; 4], b: [u32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// Multi-window dependency wave scheduler for translucent SHP replay.
///
/// Within one wave, distinct windows are pairwise disjoint in screen space so
/// disjoint plumes never fight over a single 128-slot replay window. When a
/// draw overlaps multiple disjoint windows in the same wave and their combined
/// size stays within [`WINDOW`] (and overlaps within [`MAX_REPLAY`]), the
/// windows merge small-to-large into one window in that same wave.
struct TranslucentBatches {
    size: [u32; 2],
    columns: u32,
    grid: Vec<Tile>,
    touched: Vec<usize>,
    entries: Vec<(usize, usize)>,
    commands: Vec<Scheduled>,
    windows: Vec<Window>,
    window_count: usize,
    wave_windows: Vec<Vec<usize>>,
    wave_count: usize,
    overlap_windows: Vec<usize>,
    tile_dependencies: usize,
}

impl Default for TranslucentBatches {
    fn default() -> Self {
        Self {
            size: [0; 2],
            columns: 0,
            grid: Vec::new(),
            touched: Vec::new(),
            entries: Vec::new(),
            commands: Vec::new(),
            windows: Vec::new(),
            window_count: 0,
            wave_windows: Vec::new(),
            wave_count: 0,
            overlap_windows: Vec::new(),
            tile_dependencies: 0,
        }
    }
}

impl TranslucentBatches {
    fn begin_span(&mut self, size: [u32; 2]) {
        for index in self.touched.drain(..) {
            self.grid[index] = Tile::default();
        }
        self.entries.clear();
        if self.size != size {
            self.size = size;
            self.columns = size[0].div_ceil(TILE);
            let cells = (self.columns as usize)
                .checked_mul(size[1].div_ceil(TILE) as usize)
                .expect("translucent tile extent fits address space");
            self.grid.clear();
            self.grid.resize(cells, Tile::default());
        }
        self.commands.clear();
        for win in &mut self.windows[..self.window_count] {
            win.members.clear();
            win.has_replays = false;
        }
        self.window_count = 0;
        for wave in &mut self.wave_windows[..self.wave_count] {
            wave.clear();
        }
        self.wave_count = 0;
        self.overlap_windows.clear();
        self.tile_dependencies = 0;
    }

    fn alloc_window(&mut self, wave: usize, atlas_slot: usize, bounds: [u32; 4]) -> usize {
        let win_id = self.window_count;
        self.window_count += 1;
        if win_id < self.windows.len() {
            let win = &mut self.windows[win_id];
            win.wave = wave;
            win.atlas_slot = atlas_slot;
            win.bounds = bounds;
            win.members.clear();
            win.has_replays = false;
        } else {
            self.windows.push(Window {
                wave,
                atlas_slot,
                bounds,
                members: Vec::new(),
                has_replays: false,
            });
        }
        if wave >= self.wave_count {
            self.wave_count = wave + 1;
            if self.wave_windows.len() < self.wave_count {
                self.wave_windows.resize_with(self.wave_count, Vec::new);
            }
        }
        self.wave_windows[wave].push(win_id);
        win_id
    }

    fn push(&mut self, draw: TranslucentShpCommand, rect: [u32; 4], replayable: bool) -> bool {
        let [x, y, width, height] = rect;
        let (Some(right), Some(bottom)) = (x.checked_add(width), y.checked_add(height)) else {
            return false;
        };
        if width == 0
            || height == 0
            || right > self.size[0]
            || bottom > self.size[1]
            || right > u32::from(u16::MAX)
            || bottom > u32::from(u16::MAX)
        {
            return false;
        }
        let x0 = x / TILE;
        let x1 = (right - 1) / TILE;
        let y0 = y / TILE;
        let y1 = (bottom - 1) / TILE;

        // Single walk over covered tiles: find the earliest valid wave and
        // collect distinct overlapping windows in that wave.
        let mut wave = 0usize;
        self.overlap_windows.clear();
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let tile = self.grid[(ty * self.columns + tx) as usize];
                self.tile_dependencies += 1;
                if tile.forgotten_end > wave {
                    wave = tile.forgotten_end;
                    self.overlap_windows.clear();
                }
                let mut entry = tile.head;
                while entry != END {
                    let (other_idx, next) = self.entries[entry];
                    let other = &self.commands[other_idx];
                    if other.wave + 1 >= wave && intersects(other.rect, rect) {
                        let can_share =
                            other.replayable && other.draw.atlas_slot == draw.atlas_slot;
                        let needed = other.wave + usize::from(!can_share);
                        if needed > wave {
                            wave = needed;
                            self.overlap_windows.clear();
                        }
                        if can_share
                            && other.wave == wave
                            && !self.overlap_windows.contains(&other.window)
                        {
                            self.overlap_windows.push(other.window);
                        }
                    }
                    entry = next;
                }
            }
        }

        let (window, slot, earlier) = if self.overlap_windows.is_empty() {
            let win_id = self.alloc_window(wave, draw.atlas_slot, rect);
            (win_id, 0u8, 0u128)
        } else {
            let total_len: usize = self
                .overlap_windows
                .iter()
                .map(|&w| self.windows[w].members.len())
                .sum::<usize>()
                + 1;
            let same_atlas = self
                .overlap_windows
                .iter()
                .all(|&w| self.windows[w].atlas_slot == draw.atlas_slot);
            let mut can_join = total_len <= WINDOW && same_atlas;
            if can_join {
                let mut overlap_count = 0u32;
                for &win_id in &self.overlap_windows {
                    for &other_idx in &self.windows[win_id].members {
                        if intersects(self.commands[other_idx].rect, rect) {
                            overlap_count += 1;
                        }
                    }
                }
                can_join = overlap_count <= MAX_REPLAY;
            }
            if can_join {
                // Small-to-large merge keeps per-command moves O(log WINDOW).
                let target = *self
                    .overlap_windows
                    .iter()
                    .max_by_key(|&&w| self.windows[w].members.len())
                    .expect("non-empty overlap windows");
                for i in 0..self.overlap_windows.len() {
                    let win_id = self.overlap_windows[i];
                    if win_id == target {
                        continue;
                    }
                    let shift = self.windows[target].members.len() as u32;
                    let other_bounds = self.windows[win_id].bounds;
                    let other_replays = self.windows[win_id].has_replays;
                    let mut moved = std::mem::take(&mut self.windows[win_id].members);
                    self.windows[win_id].has_replays = false;
                    for &other_idx in &moved {
                        let cmd = &mut self.commands[other_idx];
                        cmd.window = target;
                        cmd.slot += shift as u8;
                        cmd.earlier <<= shift;
                    }
                    self.windows[target].members.extend(moved.drain(..));
                    self.windows[target].bounds = union(self.windows[target].bounds, other_bounds);
                    self.windows[target].has_replays |= other_replays;
                    // Return capacity to `win_id` for future spans.
                    self.windows[win_id].members = moved;
                }
                let mut earlier = 0u128;
                for (slot, &other_idx) in self.windows[target].members.iter().enumerate() {
                    if intersects(self.commands[other_idx].rect, rect) {
                        earlier |= 1u128 << slot;
                    }
                }
                debug_assert!(earlier != 0);
                let slot = self.windows[target].members.len() as u8;
                self.windows[target].bounds = union(self.windows[target].bounds, rect);
                self.windows[target].has_replays = true;
                (target, slot, earlier)
            } else {
                wave += 1;
                let win_id = self.alloc_window(wave, draw.atlas_slot, rect);
                (win_id, 0u8, 0u128)
            }
        };

        let index = self.commands.len();
        self.windows[window].members.push(index);
        self.commands.push(Scheduled {
            draw,
            rect,
            replayable,
            earlier,
            wave,
            window,
            slot,
        });

        // Pass 3: record `index` in each covered tile's history.
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let cell = (ty * self.columns + tx) as usize;
                let tile = &mut self.grid[cell];
                if tile.head == END {
                    self.touched.push(cell);
                }
                if tile.listed == TILE_LIST {
                    let mut entry = tile.head;
                    for _ in 1..TILE_LIST / 2 {
                        entry = self.entries[entry].1;
                    }
                    let mut forgotten = std::mem::replace(&mut self.entries[entry].1, END);
                    while forgotten != END {
                        let (other_idx, next) = self.entries[forgotten];
                        tile.forgotten_end =
                            tile.forgotten_end.max(self.commands[other_idx].wave + 1);
                        forgotten = next;
                    }
                    tile.listed = TILE_LIST / 2;
                }
                self.entries.push((index, tile.head));
                tile.head = self.entries.len() - 1;
                tile.listed += 1;
            }
        }
        true
    }
}

/// Resolved live pass of one translucent SHP wave, left as a [`LiveTail`] for
/// the last wave so it can fold into a following ordinary pass.
pub(super) struct TranslucentResolve {
    scissor: [u32; 4],
    windows: Vec<ResolvedWindow>,
}

struct ResolvedWindow {
    atlas_slot: usize,
    records: (wgpu::BindGroup, u32),
    count: u32,
}

pub(super) struct TranslucentShpGpu {
    pipeline: wgpu::RenderPipeline,
    records: UniformWindows,
    batches: TranslucentBatches,
    scratch_records: Vec<TranslucentRecord>,
    disjoint_records: Vec<TranslucentRecord>,
}

impl TranslucentShpGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        batch: &BatchRenderer,
        snapshot_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let records = UniformWindows::new(
            device,
            queue,
            "Translucent SHP replay windows",
            0,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            (WINDOW * std::mem::size_of::<TranslucentRecord>()) as u64,
            16,
        );
        // `replay_mask` shifts a 32-bit mask right until zero (<= 32 iterations
        // per lane, <= 128 total, and capped to MAX_REPLAY active bits by CPU).
        let shader = crate::render::gpu::bounded_loop_module(
            device,
            wgpu::ShaderModuleDescriptor {
                label: Some("Translucent SHP replay"),
                source: wgpu::ShaderSource::Wgsl(shader_source().into()),
            },
        );
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Translucent SHP replay layout"),
            bind_group_layouts: &[
                Some(batch.camera_bind_group_layout()),
                Some(batch.texture_bind_group_layout()),
                Some(snapshot_layout),
                Some(records.layout()),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fs_translucent"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_translucent"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_translucent"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            // Live depth stays attached so the last wave folds into a
            // following ordinary pass (`LiveTail`), never written here.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            records,
            batches: TranslucentBatches::default(),
            scratch_records: Vec::with_capacity(WINDOW),
            disjoint_records: Vec::with_capacity(WINDOW),
        }
    }

    pub(super) fn begin_frame(&mut self) {
        self.records.begin_frame();
    }
}

impl TerrainDrawRenderer {
    /// Draw a stage of non-warping, non-Z-writing translucent SHPs in parent
    /// order using windowed replay waves. Leaves the last wave's live pass as
    /// a [`LiveTail`] so it can fold into a following ordinary pass.
    pub fn draw_translucent_span<'a>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        atlas: &impl Fn(usize) -> Option<&'a BatchTexture>,
        buffer: &wgpu::Buffer,
        instances: &[SpriteInstance],
        commands: &[TranslucentShpCommand],
        tactical: [u32; 4],
    ) -> (TerrainBatchStats, Option<LiveTail>) {
        let size = self.targets.as_ref().map_or([0, 0], |t| {
            [t.source_color.width(), t.source_color.height()]
        });
        let camera = self.camera;
        let max_w = size[0].min(camera.screen_size[0].max(0.0) as u32);
        let max_h = size[1].min(camera.screen_size[1].max(0.0) as u32);
        let scissor = [
            tactical[0].min(max_w),
            tactical[1].min(max_h),
            tactical[2].min(max_w.saturating_sub(tactical[0])),
            tactical[3].min(max_h.saturating_sub(tactical[1])),
        ];
        if scissor[2] == 0 || scissor[3] == 0 {
            return (TerrainBatchStats::default(), None);
        }
        let mut batches = std::mem::take(&mut self.translucent.batches);
        batches.begin_span(size);
        let camera_ok = camera_supports_replay(&camera);
        let mut stats = TerrainBatchStats::default();
        let mut tail: Option<LiveTail> = None;

        for &command in commands {
            let Some(page) = atlas(command.atlas_slot) else {
                continue;
            };
            let instance = &instances[command.index as usize];
            let Some(rect) = piece_scissor(instance, camera, scissor) else {
                continue;
            };
            let replayable = camera_ok && instance_replayable(&camera, instance, page);
            if !batches.push(command, rect, replayable) {
                // Out-of-bounds or oversized rect fallback: flush scheduled
                // waves first, then replay this piece alone in its own wave.
                stats.accumulate(self.flush_translucent_batches(
                    encoder, color, depth, batch, atlas, buffer, instances, &batches, scissor,
                    &mut tail,
                ));
                let single = Scheduled {
                    draw: command,
                    rect,
                    replayable: false,
                    earlier: 0,
                    wave: 0,
                    window: 0,
                    slot: 0,
                };
                stats.accumulate(self.draw_translucent_single(
                    encoder,
                    color,
                    depth,
                    batch,
                    atlas,
                    buffer,
                    &instances[command.index as usize],
                    single,
                    &mut tail,
                ));
                batches.begin_span(size);
            }
        }
        stats.accumulate(self.flush_translucent_batches(
            encoder, color, depth, batch, atlas, buffer, instances, &batches, scissor, &mut tail,
        ));
        self.translucent.batches = batches;
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        if stats.waves > 0 {
            self.packed_stats.stages += 1;
        }
        (stats, tail)
    }

    fn flush_translucent_batches<'a>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        atlas: &impl Fn(usize) -> Option<&'a BatchTexture>,
        buffer: &wgpu::Buffer,
        instances: &[SpriteInstance],
        batches: &TranslucentBatches,
        scissor: [u32; 4],
        tail: &mut Option<LiveTail>,
    ) -> TerrainBatchStats {
        let mut stats = TerrainBatchStats {
            pieces: batches.commands.len(),
            waves: 0,
            passes: 0,
            tile_dependencies: batches.tile_dependencies,
        };
        if batches.wave_count == 0 {
            return stats;
        }
        let mut scratch_records = std::mem::take(&mut self.translucent.scratch_records);
        let mut disjoint_records = std::mem::take(&mut self.translucent.disjoint_records);
        for wave_idx in 0..batches.wave_count {
            let win_ids = &batches.wave_windows[wave_idx];
            let active_windows = win_ids
                .iter()
                .copied()
                .filter(|&w| !batches.windows[w].members.is_empty());
            if active_windows.clone().next().is_none() {
                continue;
            }
            if let Some(previous) = tail.take() {
                stats.passes +=
                    self.flush_tail(encoder, color, depth, previous, batch, atlas, buffer);
            }
            // Snapshot each window's bounding box in one instanced draw.
            let target_size = self.target_size();
            let (rect_chunk, rect_range) = self.push_ndc_rects(
                target_size,
                active_windows.clone().map(|win_id| batches.windows[win_id].bounds),
            );
            {
                let targets = self
                    .targets
                    .as_ref()
                    .expect("terrain prepare precedes drawing");
                let attachment = |view| {
                    Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Translucent SHP snapshot wave"),
                    color_attachments: &[attachment(&targets.words), attachment(&targets.depth)],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.snapshot_pipeline);
                pass.set_bind_group(0, &targets.source, &[]);
                pass.set_vertex_buffer(0, self.rects.buffer(rect_chunk).slice(..));
                pass.draw(0..6, rect_range);
            }
            self.submission.note_closed_passes(encoder, 1);
            stats.passes += 1;
            stats.waves += 1;

            // Pack pure disjoint windows on the same atlas page into batches of
            // up to WINDOW draws so each batch renders in one instanced draw
            // call; replaying windows keep their own exact slot numbering.
            let mut resolved_windows = Vec::new();
            disjoint_records.clear();
            let mut disjoint_atlas: Option<usize> = None;
            let flush_disjoint = |records_gpu: &mut UniformWindows,
                                  resolved: &mut Vec<ResolvedWindow>,
                                  buf: &mut Vec<TranslucentRecord>,
                                  atlas_slot: &mut Option<usize>| {
                if let Some(slot) = atlas_slot.take()
                    && !buf.is_empty()
                {
                    let uploaded = records_gpu.write(bytemuck::cast_slice(buf));
                    resolved.push(ResolvedWindow {
                        atlas_slot: slot,
                        records: uploaded,
                        count: buf.len() as u32,
                    });
                    buf.clear();
                }
            };
            #[cfg(any(test, feature = "test-support", feature = "perf"))]
            let mut wave_pieces = 0usize;
            for win_id in active_windows {
                let win = &batches.windows[win_id];
                #[cfg(any(test, feature = "test-support", feature = "perf"))]
                {
                    wave_pieces += win.members.len();
                }
                if win.has_replays {
                    scratch_records.clear();
                    for &cmd_idx in &win.members {
                        let cmd = &batches.commands[cmd_idx];
                        scratch_records.push(TranslucentRecord::new(
                            &instances[cmd.draw.index as usize],
                            cmd,
                        ));
                    }
                    let uploaded = self
                        .translucent
                        .records
                        .write(bytemuck::cast_slice(&scratch_records));
                    resolved_windows.push(ResolvedWindow {
                        atlas_slot: win.atlas_slot,
                        records: uploaded,
                        count: win.members.len() as u32,
                    });
                } else {
                    if disjoint_atlas.is_some_and(|slot| slot != win.atlas_slot)
                        || disjoint_records.len() + win.members.len() > WINDOW
                    {
                        flush_disjoint(
                            &mut self.translucent.records,
                            &mut resolved_windows,
                            &mut disjoint_records,
                            &mut disjoint_atlas,
                        );
                    }
                    disjoint_atlas = Some(win.atlas_slot);
                    for &cmd_idx in &win.members {
                        let cmd = &batches.commands[cmd_idx];
                        disjoint_records.push(TranslucentRecord::new(
                            &instances[cmd.draw.index as usize],
                            cmd,
                        ));
                    }
                }
            }
            flush_disjoint(
                &mut self.translucent.records,
                &mut resolved_windows,
                &mut disjoint_records,
                &mut disjoint_atlas,
            );
            #[cfg(any(test, feature = "test-support", feature = "perf"))]
            {
                self.packed_stats.waves += 1;
                self.packed_stats.passes += 1;
                self.packed_stats.pieces += wave_pieces;
            }
            *tail = Some(LiveTail(Tail::Translucent(TranslucentResolve {
                scissor,
                windows: resolved_windows,
            })));
        }
        self.translucent.scratch_records = scratch_records;
        self.translucent.disjoint_records = disjoint_records;
        stats
    }

    fn draw_translucent_single<'a>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        atlas: &impl Fn(usize) -> Option<&'a BatchTexture>,
        buffer: &wgpu::Buffer,
        instance: &SpriteInstance,
        single: Scheduled,
        tail: &mut Option<LiveTail>,
    ) -> TerrainBatchStats {
        let mut passes = 0;
        if let Some(previous) = tail.take() {
            passes += self.flush_tail(encoder, color, depth, previous, batch, atlas, buffer);
        }
        let target_size = self.target_size();
        let (rect_chunk, rect_range) = self.push_ndc_rects(target_size, [single.rect]);
        {
            let targets = self
                .targets
                .as_ref()
                .expect("terrain prepare precedes drawing");
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Translucent SHP snapshot fallback"),
                color_attachments: &[attachment(&targets.words), attachment(&targets.depth)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.snapshot_pipeline);
            pass.set_bind_group(0, &targets.source, &[]);
            pass.set_vertex_buffer(0, self.rects.buffer(rect_chunk).slice(..));
            pass.draw(0..6, rect_range);
        }
        self.submission.note_closed_passes(encoder, 1);
        passes += 1;
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        {
            self.packed_stats.waves += 1;
            self.packed_stats.passes += 1;
            self.packed_stats.pieces += 1;
        }
        let record = TranslucentRecord::new(instance, &single);
        let uploaded = self.translucent.records.write(bytemuck::bytes_of(&record));
        *tail = Some(LiveTail(Tail::Translucent(TranslucentResolve {
            scissor: single.rect,
            windows: vec![ResolvedWindow {
                atlas_slot: single.draw.atlas_slot,
                records: uploaded,
                count: 1,
            }],
        })));
        TerrainBatchStats {
            pieces: 1,
            waves: 1,
            passes,
            tile_dependencies: 0,
        }
    }

    pub(super) fn resolve_translucent<'a>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        resolve: &TranslucentResolve,
        batch: &BatchRenderer,
        atlas: &impl Fn(usize) -> Option<&'a BatchTexture>,
    ) -> usize {
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        {
            self.packed_stats.passes += 1;
        }
        self.live_pass(
            encoder,
            color,
            depth,
            "Translucent SHP replay wave",
            |renderer, pass| {
                renderer.record_translucent_resolve(pass, resolve, batch, atlas);
            },
        )
    }

    pub(super) fn record_translucent_resolve<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        resolve: &TranslucentResolve,
        batch: &BatchRenderer,
        atlas: &impl Fn(usize) -> Option<&'a BatchTexture>,
    ) {
        let targets = self
            .targets
            .as_ref()
            .expect("terrain prepare precedes drawing");
        pass.set_pipeline(&self.translucent.pipeline);
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(2, &targets.snapshot, &[]);
        let [sx, sy, sw, sh] = resolve.scissor;
        pass.set_scissor_rect(sx, sy, sw, sh);
        let mut bound_atlas: Option<usize> = None;
        for window in &resolve.windows {
            if bound_atlas != Some(window.atlas_slot) {
                let texture = atlas(window.atlas_slot).expect("scheduled atlas remains available");
                pass.set_bind_group(1, &texture.bind_group, &[]);
                bound_atlas = Some(window.atlas_slot);
            }
            pass.set_bind_group(3, &window.records.0, &[window.records.1]);
            // Instances rasterize in slot order; each admitted fragment replays
            // its earlier overlapping slots from the wave snapshot.
            pass.draw(0..6, 0..window.count);
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn cmd(index: u32, atlas_slot: usize) -> TranslucentShpCommand {
        TranslucentShpCommand {
            index,
            render_z: RenderZPolicy::ReadOnly,
            atlas_slot,
        }
    }

    /// 200 disjoint smoke plumes emitted in interleaved puff order must all
    /// land in a single wave instead of splitting across global 64-draw windows.
    #[test]
    fn interleaved_disjoint_plumes_fit_in_one_wave() {
        let mut batches = TranslucentBatches::default();
        batches.begin_span([2048, 1024]);
        let mut next_index = 0u32;
        for puff in 0..10 {
            for plume in 0..200 {
                let x = (plume % 25) * 64 + puff;
                let y = (plume / 25) * 96 + puff;
                assert!(batches.push(cmd(next_index, 1), [x, y, 24, 24], true));
                next_index += 1;
            }
        }
        assert_eq!(batches.wave_count, 1, "all 200 plumes compose in one wave");
        assert_eq!(batches.commands.len(), 2000);
    }

    /// Exhaustive causal-order and window-isolation check across randomized
    /// overlapping rectangles, mixed atlas pages (forcing wave breaks), and
    /// small-to-large window merges.
    #[test]
    fn randomized_overlaps_and_merges_preserve_exact_pixel_order() {
        let mut batches = TranslucentBatches::default();
        batches.begin_span([400, 300]);
        let mut seed = 0x5471_9001u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        let mut inputs = Vec::new();
        for i in 0..600u32 {
            let atlas_slot = if next() % 11 == 0 { 2 } else { 1 };
            let rect = [next() % 320, next() % 220, 8 + next() % 48, 8 + next() % 48];
            let draw = cmd(i, atlas_slot);
            inputs.push((draw, rect));
            assert!(batches.push(draw, rect, true));
        }

        // Verify window slot integrity and bounds.
        for win_id in 0..batches.window_count {
            let win = &batches.windows[win_id];
            assert!(win.members.len() <= WINDOW);
            for (slot, &cmd_idx) in win.members.iter().enumerate() {
                let c = &batches.commands[cmd_idx];
                assert_eq!(c.wave, win.wave);
                assert_eq!(c.window, win_id);
                assert_eq!(c.slot as usize, slot);
                assert_eq!(c.draw.atlas_slot, win.atlas_slot);
                assert!(c.earlier.count_ones() <= MAX_REPLAY);
                // Every bit in `earlier` is strictly below `slot`.
                assert_eq!(c.earlier >> slot, 0);
            }
        }

        // Verify exact causal ordering for every intersecting pair (i < j) and
        // strict window isolation within each wave.
        for i in 0..inputs.len() {
            let ci = batches.commands[i];
            for j in (i + 1)..inputs.len() {
                let cj = batches.commands[j];
                if !intersects(ci.rect, cj.rect) {
                    continue;
                }
                if ci.draw.atlas_slot != cj.draw.atlas_slot {
                    assert!(
                        ci.wave < cj.wave,
                        "different atlas pages must stay in separate waves: {i} vs {j}"
                    );
                } else if ci.wave == cj.wave {
                    assert_eq!(
                        ci.window, cj.window,
                        "overlapping commands in one wave must share a window: {i} vs {j}"
                    );
                    assert!(
                        ci.slot < cj.slot,
                        "earlier overlapping command must precede later in window: {i} vs {j}"
                    );
                    assert_ne!(
                        cj.earlier & (1u128 << ci.slot),
                        0,
                        "later overlapping command must set earlier bit: {i} vs {j}"
                    );
                } else {
                    assert!(
                        ci.wave < cj.wave,
                        "overlapping commands must keep causal wave order: {i} vs {j}"
                    );
                }
            }
        }
    }

    /// 20,000 identical stacked particles keep bounded tile work and split into
    /// waves capped by MAX_REPLAY + 1 per wave.
    #[test]
    fn stacked_20k_particles_bound_tile_work_and_waves() {
        let mut batches = TranslucentBatches::default();
        batches.begin_span([800, 600]);
        for i in 0..20_000u32 {
            assert!(batches.push(cmd(i, 1), [350, 250, 32, 32], true));
        }
        let per_wave = (MAX_REPLAY as usize + 1).min(WINDOW);
        assert_eq!(batches.wave_count, 20_000usize.div_ceil(per_wave));
        assert!(batches.tile_dependencies <= 160_000);
    }

    /// Mixed replayable and non-replayable draws preserve exact causality: a
    /// non-replayable draw may replay an earlier replayable draw in the same
    /// wave, but any later overlapping draw must move to the next wave and
    /// never set the non-replayable draw's bit in `earlier`.
    #[test]
    fn non_replayable_draws_fence_later_overlaps_to_next_wave() {
        let mut batches = TranslucentBatches::default();
        batches.begin_span([128, 128]);
        assert!(batches.push(cmd(0, 1), [10, 10, 24, 24], true));
        assert!(batches.push(cmd(1, 1), [14, 14, 24, 24], false));
        assert!(batches.push(cmd(2, 1), [16, 16, 24, 24], true));
        assert_eq!(batches.commands[0].wave, 0);
        assert_eq!(batches.commands[1].wave, 0);
        assert_eq!(batches.commands[1].earlier, 1u128);
        assert_eq!(batches.commands[2].wave, 1);
        assert_eq!(batches.commands[2].earlier, 0u128);
    }

    /// Out-of-bounds, zero-size and >65535 rects are rejected cleanly, and >128
    /// disjoint rects in one tile safely advance `forgotten_end` without panic.
    #[test]
    fn bounds_validation_and_tile_forgetting_behave_safely() {
        let mut batches = TranslucentBatches::default();
        batches.begin_span([128, 128]);
        assert!(!batches.push(cmd(0, 1), [0, 0, 0, 8], true));
        assert!(!batches.push(cmd(1, 1), [0, 0, 8, 0], true));
        assert!(!batches.push(cmd(2, 1), [120, 0, 16, 8], true));
        assert!(!batches.push(cmd(3, 1), [u32::MAX, 0, 2, 2], true));
        assert_eq!(batches.commands.len(), 0);

        // 160 disjoint 1x1 rects inside tile (0,0) exceed TILE_LIST (128).
        for i in 0..160u32 {
            let x = i % 32;
            let y = i / 32;
            assert!(batches.push(cmd(i, 1), [x, y, 1, 1], true));
        }
        assert!(batches.wave_count >= 2);
        // Every rect was scheduled exactly once.
        assert_eq!(batches.commands.len(), 160);
    }

    #[test]
    fn eligibility_and_camera_replay_guards_reject_exotic_inputs() {
        use crate::render::draw_state::DrawState;

        let mut inst = SpriteInstance::default();
        inst.draw_state = DrawState::from_native_selector(0, 4);
        assert!(translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));
        assert!(translucent_shp_eligible(&inst, RenderZPolicy::None));
        assert!(!translucent_shp_eligible(&inst, RenderZPolicy::ReadWrite));
        assert!(!translucent_shp_eligible(
            &inst,
            RenderZPolicy::AlphaReadWrite
        ));
        // Warp bit (8) stays on PackedAlone.
        inst.draw_state = DrawState::from_native_selector(0, 4 | 8);
        assert!(!translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));
        // Z-shape / unit-composite gradient bits stay on Packed.
        inst.draw_state = DrawState::from_native_selector(0, 4);
        inst.z_gradient = 0x100;
        assert!(!translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));
        inst.z_gradient = 0x1000;
        assert!(!translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));
        // Unclipped HD composite rect bit (0x2000) needs zshape_origin, so it stays on Packed.
        inst.z_gradient = crate::render::native_z::Z_GRADIENT_COMPOSITE_RECT_FLAG;
        assert!(!translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));
        // Raw-frame bit (0x4000) is plain and eligible.
        inst.z_gradient = crate::render::native_z::Z_GRADIENT_RAW_FRAME_FLAG;
        assert!(translucent_shp_eligible(&inst, RenderZPolicy::ReadOnly));

        let mut cam = CameraUniform {
            screen_size: [1024.0, 768.0],
            camera_pos: [0.0, 0.0],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
            subpixel_offset: [0.0; 2],
        };
        assert!(camera_supports_replay(&cam));
        cam.zoom = 1.5;
        assert!(camera_supports_replay(&cam));
        cam.zoom = 0.9991;
        assert!(!camera_supports_replay(&cam));
        cam.zoom = 2.0f32.powf(0.25);
        assert!(!camera_supports_replay(&cam));
        cam.zoom = 1.0;
        cam.camera_pos = [f32::NAN, 0.0];
        assert!(!camera_supports_replay(&cam));
    }
}
