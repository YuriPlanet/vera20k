//! Sub-cell lepton lightmap for smooth, band-free point-light rendering.
//!
//! Accumulates active point lights (positive lamps, coloured lamps, negative
//! dark posts, and radiation sites) onto a fixed world-space `Rgba16Float`
//! grid indexed directly by lepton coordinates. Each texel stores the signed
//! additive `(delta_r, delta_g, delta_b, delta_intensity)` sum in `1.0 == 1000`
//! milli-units so bilinear sampling in world shaders produces continuous,
//! zoom- and pan-invariant light pools free of 53/27-row and RGB565 banding.
//!
//! When smooth lighting is disabled (the retail default), no map-sized texture
//! is allocated and the GPU binds a 1×1 neutral zero fallback with
//! `enabled = 0.0`.
//!
//! ## Dependency rules
//! - Part of render/ — reads `PointLight` from map/lighting and constants from
//!   util/lepton.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable)
)]

use wgpu::util::DeviceExt;

use crate::map::lighting::PointLight;
use crate::util::lepton::LEPTONS_PER_CELL_I32;

/// Maximum texture dimension targeted for the sub-cell lightmap so memory stays
/// bounded across desktop, mobile, and WebGL2 devices while retaining 8×
/// sub-cell (32-lepton) resolution on maps up to 256×256 cells.
const MAX_LIGHTMAP_DIM: u32 = 2048;

/// Retail default tint sentinel emitted by building light rules when a map
/// lamp specifies `LightIntensity=` / `LightVisibility=` without explicit
/// `LightRedTint=` / `LightGreenTint=` / `LightBlueTint=`.
const DEFAULT_WHITE_TINT_SENTINEL: [i32; 3] = [1_000_000; 3];

/// Safe finite magnitude bound for IEEE-754 binary16 packing.
const F16_CLAMP_LIMIT: f32 = 60_000.0;

/// GPU uniform parameters accompanying the smooth sub-cell lepton lightmap on
/// bind group 0 (`@binding(5)`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SmoothLightParams {
    /// `1.0` when smooth lighting is active on this camera bind group, `0.0`
    /// otherwise.
    pub enabled: f32,
    /// Lightmap texels per world lepton (`subcells / 256.0`).
    pub texels_per_lepton: f32,
    /// Reciprocal texture dimensions (`[1.0 / width, 1.0 / height]`).
    pub inv_size: [f32; 2],
    /// Unquantized scenario normal RGB (`1.0 == 1000` milli-units).
    pub scenario_rgb: [f32; 3],
    /// `1.0` when a global alternate/retint override replaces point-light hues.
    pub override_mode: f32,
    /// Active ColorScheme RGB (`1.0 == 1000` milli-units).
    pub scheme_rgb: [f32; 3],
    /// Explicit padding for 16-byte WebGL2 uniform block alignment.
    pub _pad: f32,
}

const _: () = assert!(std::mem::size_of::<SmoothLightParams>() == 48);

impl Default for SmoothLightParams {
    fn default() -> Self {
        Self {
            enabled: 0.0,
            texels_per_lepton: 0.0,
            inv_size: [1.0, 1.0],
            scenario_rgb: [1.0, 1.0, 1.0],
            override_mode: 0.0,
            scheme_rgb: [1.0, 1.0, 1.0],
            _pad: 0.0,
        }
    }
}

/// Owned 1×1 zero `Rgba16Float` fallback used when smooth lighting is off and
/// on UI / surface camera bind groups.
pub struct NeutralSmoothLight {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub uniform: wgpu::Buffer,
}

/// Create the 1×1 neutral zero fallback resources for bind group 0.
pub fn neutral_gpu_source(device: &wgpu::Device, queue: &wgpu::Queue) -> NeutralSmoothLight {
    let view = create_lightmap_texture(device, queue, [1, 1], &[0u8; 8])
        .create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = create_lightmap_sampler(device);
    let params = SmoothLightParams::default();
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Neutral Smooth Light Params"),
        contents: &crate::render::webgl::uniform_bytes(device, bytemuck::bytes_of(&params)),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    NeutralSmoothLight {
        view,
        sampler,
        uniform,
    }
}

fn create_lightmap_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Smooth Lightmap Linear Sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

fn create_lightmap_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    initial_bytes: &[u8],
) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Smooth Sub-Cell Lepton Lightmap"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if !initial_bytes.is_empty() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            initial_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0].max(1) * 8),
                rows_per_image: Some(size[1].max(1)),
            },
            wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

/// Convert an `f32` value to IEEE-754 binary16 (`f16`) bits with
/// round-to-nearest-even, clamping out-of-range magnitudes to finite bounds.
pub fn f32_to_f16(value: f32) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    let clamped = value.clamp(-F16_CLAMP_LIMIT, F16_CLAMP_LIMIT);
    let bits = clamped.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;

    if exp == 0 {
        return sign;
    }

    let unbiased = exp - 127;
    if unbiased < -24 {
        return sign;
    }
    if unbiased < -14 {
        // Subnormal binary16 value: implicit leading 1 shifted right.
        let shift = (-14 - unbiased) as u32 + 13;
        let full_mant = mant | 0x0080_0000;
        let half_lsb = 1u32 << (shift - 1);
        let remainder = full_mant & ((1u32 << shift) - 1);
        let mut sub = full_mant >> shift;
        if remainder > half_lsb || (remainder == half_lsb && (sub & 1) != 0) {
            sub += 1;
        }
        return sign | (sub as u16);
    }
    if unbiased > 15 {
        // Clamped well below 65504, so this is only a defensive fallback.
        return sign | 0x7BFF;
    }

    let f16_exp = (unbiased + 15) as u32;
    let remainder = mant & 0x1FFF;
    let mut f16_mant = mant >> 13;
    if remainder > 0x1000 || (remainder == 0x1000 && (f16_mant & 1) != 0) {
        f16_mant += 1;
        if f16_mant == 0x0400 {
            let next_exp = f16_exp + 1;
            if next_exp >= 31 {
                return sign | 0x7BFF;
            }
            return sign | ((next_exp as u16) << 10);
        }
    }
    sign | ((f16_exp as u16) << 10) | (f16_mant as u16)
}

/// Choose the highest power-of-two sub-cell resolution in `{1, 2, 4, 8}` that
/// fits `map_cells` within `min(max_texture_dim, 2048)` texels on each axis.
pub fn choose_subcells(map_cells: [u16; 2], max_texture_dim: u32) -> u32 {
    let cap = max_texture_dim.min(MAX_LIGHTMAP_DIM).max(1);
    let max_side = u32::from(map_cells[0].max(map_cells[1])).max(1);
    for sub in [8u32, 4, 2, 1] {
        if max_side.saturating_mul(sub) <= cap {
            return sub;
        }
    }
    1
}

/// Normalized floating-point point light ready for sub-cell accumulation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct NormalizedLight {
    center_x: f32,
    center_y: f32,
    radius: f32,
    inv_radius: f32,
    delta: [f32; 4],
}

fn normalize_point_light(light: &PointLight) -> Option<NormalizedLight> {
    if !light.active || !light.detail || light.radius_leptons <= 0 {
        return None;
    }
    // Custom map lamps that omit any `Light*Tint=` channel inherit the
    // `1_000_000` default white sentinel on the omitted channel(s), which
    // saturates almost immediately into a hard disc. In smooth mode, map that
    // exact sentinel per channel to neutral `+1.0` (`1000` milli-units) so the
    // pool reaches the same bright center while fading smoothly to the edge.
    let tint = [0, 1, 2].map(|c| {
        if light.tint[c] == DEFAULT_WHITE_TINT_SENTINEL[c] {
            1.0
        } else {
            light.tint[c] as f32 / 1000.0
        }
    });
    let intensity = light.intensity as f32 / 1000.0;
    if intensity == 0.0 && tint == [0.0; 3] {
        return None;
    }
    let radius = light.radius_leptons as f32;
    Some(NormalizedLight {
        center_x: light.center_x as f32,
        center_y: light.center_y as f32,
        radius,
        inv_radius: 1.0 / radius,
        delta: [tint[0], tint[1], tint[2], intensity],
    })
}

/// Inclusive texel bounding box `[min_x, min_y, max_x, max_y]` covered by a
/// point light, or `None` if completely outside the texture bounds.
fn light_texel_bounds(
    light: &NormalizedLight,
    step_leptons: f32,
    tex_size: [u32; 2],
) -> Option<[u32; 4]> {
    if tex_size[0] == 0 || tex_size[1] == 0 {
        return None;
    }
    let max_x_bound = (tex_size[0] - 1) as i32;
    let max_y_bound = (tex_size[1] - 1) as i32;
    let x0 = ((light.center_x - light.radius) / step_leptons).floor() as i32;
    let x1 = ((light.center_x + light.radius) / step_leptons).ceil() as i32;
    let y0 = ((light.center_y - light.radius) / step_leptons).floor() as i32;
    let y1 = ((light.center_y + light.radius) / step_leptons).ceil() as i32;
    if x1 < 0 || y1 < 0 || x0 > max_x_bound || y0 > max_y_bound {
        return None;
    }
    Some([
        x0.clamp(0, max_x_bound) as u32,
        y0.clamp(0, max_y_bound) as u32,
        x1.clamp(0, max_x_bound) as u32,
        y1.clamp(0, max_y_bound) as u32,
    ])
}

fn union_rect(current: Option<[u32; 4]>, add: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (current, add) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Pure CPU backing grid for the sub-cell lepton lightmap (dirty-rect
/// accumulation and bilinear sampling for deterministic unit tests).
#[derive(Debug, Clone)]
pub struct SmoothLightmapGrid {
    map_cells: [u16; 2],
    subcells: u32,
    tex_size: [u32; 2],
    step_leptons: f32,
    accum: Vec<[f32; 4]>,
    applied: Vec<NormalizedLight>,
}

impl SmoothLightmapGrid {
    /// Allocate a zero-initialized CPU lightmap grid for `map_cells`.
    pub fn new(map_cells: [u16; 2], max_texture_dim: u32) -> Self {
        let subcells = choose_subcells(map_cells, max_texture_dim);
        let cap = max_texture_dim.min(MAX_LIGHTMAP_DIM).max(1);
        let tex_w = (u32::from(map_cells[0]).saturating_mul(subcells))
            .clamp(1, cap);
        let tex_h = (u32::from(map_cells[1]).saturating_mul(subcells))
            .clamp(1, cap);
        let step_leptons = LEPTONS_PER_CELL_I32 as f32 / subcells as f32;
        Self {
            map_cells,
            subcells,
            tex_size: [tex_w, tex_h],
            step_leptons,
            accum: vec![[0.0; 4]; (tex_w as usize) * (tex_h as usize)],
            applied: Vec::new(),
        }
    }

    pub fn map_cells(&self) -> [u16; 2] {
        self.map_cells
    }

    pub fn subcells(&self) -> u32 {
        self.subcells
    }

    pub fn tex_size(&self) -> [u32; 2] {
        self.tex_size
    }

    pub fn texels_per_lepton(&self) -> f32 {
        self.subcells as f32 / LEPTONS_PER_CELL_I32 as f32
    }

    pub fn inv_size(&self) -> [f32; 2] {
        [1.0 / self.tex_size[0] as f32, 1.0 / self.tex_size[1] as f32]
    }

    /// Reconcile the CPU accumulator against `lights`, recomputing only the
    /// union bounding box of added, removed, or modified lights from scratch so
    /// no floating-point drift ever accumulates. Returns the inclusive dirty
    /// texel rect `[x0, y0, x1, y1]` if any texel changed.
    pub fn update<'a>(&mut self, lights: impl IntoIterator<Item = &'a PointLight>) -> Option<[u32; 4]> {
        let mut next: Vec<NormalizedLight> = lights
            .into_iter()
            .filter_map(normalize_point_light)
            .collect();
        // Sort deterministically so diffing is order-independent even if a
        // caller iterates a map in a different order.
        next.sort_by(|a, b| {
            a.center_x
                .total_cmp(&b.center_x)
                .then_with(|| a.center_y.total_cmp(&b.center_y))
                .then_with(|| a.radius.total_cmp(&b.radius))
                .then_with(|| a.delta[0].total_cmp(&b.delta[0]))
                .then_with(|| a.delta[1].total_cmp(&b.delta[1]))
                .then_with(|| a.delta[2].total_cmp(&b.delta[2]))
                .then_with(|| a.delta[3].total_cmp(&b.delta[3]))
        });
        if next == self.applied {
            return None;
        }
        let mut dirty: Option<[u32; 4]> = None;
        let mut i = 0usize;
        let mut j = 0usize;
        while i < self.applied.len() && j < next.len() {
            let a = &self.applied[i];
            let b = &next[j];
            let ord = a
                .center_x
                .total_cmp(&b.center_x)
                .then_with(|| a.center_y.total_cmp(&b.center_y))
                .then_with(|| a.radius.total_cmp(&b.radius))
                .then_with(|| a.delta[0].total_cmp(&b.delta[0]))
                .then_with(|| a.delta[1].total_cmp(&b.delta[1]))
                .then_with(|| a.delta[2].total_cmp(&b.delta[2]))
                .then_with(|| a.delta[3].total_cmp(&b.delta[3]));
            match ord {
                std::cmp::Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => {
                    dirty = union_rect(
                        dirty,
                        light_texel_bounds(a, self.step_leptons, self.tex_size),
                    );
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    dirty = union_rect(
                        dirty,
                        light_texel_bounds(b, self.step_leptons, self.tex_size),
                    );
                    j += 1;
                }
            }
        }
        for a in &self.applied[i..] {
            dirty = union_rect(
                dirty,
                light_texel_bounds(a, self.step_leptons, self.tex_size),
            );
        }
        for b in &next[j..] {
            dirty = union_rect(
                dirty,
                light_texel_bounds(b, self.step_leptons, self.tex_size),
            );
        }
        self.applied = next;
        let rect = dirty?;
        self.recompute_rect(rect);
        Some(rect)
    }

    /// Recompute every texel inside `rect = [x0, y0, x1, y1]` fresh from all
    /// currently active lights intersecting it.
    fn recompute_rect(&mut self, rect: [u32; 4]) {
        let [rx0, ry0, rx1, ry1] = rect;
        let width = self.tex_size[0] as usize;
        for ty in ry0..=ry1 {
            let row_start = (ty as usize) * width + rx0 as usize;
            let row_end = (ty as usize) * width + rx1 as usize + 1;
            if let Some(slice) = self.accum.get_mut(row_start..row_end) {
                slice.fill([0.0; 4]);
            }
        }
        let step = self.step_leptons;
        for light in &self.applied {
            let Some([lx0, ly0, lx1, ly1]) = light_texel_bounds(light, step, self.tex_size) else {
                continue;
            };
            let x0 = lx0.max(rx0);
            let y0 = ly0.max(ry0);
            let x1 = lx1.min(rx1);
            let y1 = ly1.min(ry1);
            if x0 > x1 || y0 > y1 {
                continue;
            }
            let r_sq = light.radius * light.radius;
            let [dr, dg, db, di] = light.delta;
            for ty in y0..=y1 {
                let dy = ty as f32 * step - light.center_y;
                let dy_sq = dy * dy;
                if dy_sq >= r_sq {
                    continue;
                }
                let row_base = (ty as usize) * width;
                for tx in x0..=x1 {
                    let dx = tx as f32 * step - light.center_x;
                    let dist_sq = dx * dx + dy_sq;
                    if dist_sq < r_sq {
                        let f = 1.0 - dist_sq.sqrt() * light.inv_radius;
                        if let Some(slot) = self.accum.get_mut(row_base + tx as usize) {
                            slot[0] += dr * f;
                            slot[1] += dg * f;
                            slot[2] += db * f;
                            slot[3] += di * f;
                        }
                    }
                }
            }
        }
    }

    /// Pack the inclusive texel rectangle `[x0, y0, x1, y1]` into `out` as
    /// tightly-packed `Rgba16Float` (`4 × u16` per texel).
    pub fn pack_rect_f16(&self, rect: [u32; 4], out: &mut Vec<u16>) {
        let [x0, y0, x1, y1] = rect;
        let dirty_w = (x1 - x0 + 1) as usize;
        let dirty_h = (y1 - y0 + 1) as usize;
        out.clear();
        out.reserve(dirty_w * dirty_h * 4);
        let width = self.tex_size[0] as usize;
        for ty in y0..=y1 {
            let row_start = (ty as usize) * width + x0 as usize;
            let row_end = row_start + dirty_w;
            if let Some(slice) = self.accum.get(row_start..row_end) {
                for px in slice {
                    out.push(f32_to_f16(px[0]));
                    out.push(f32_to_f16(px[1]));
                    out.push(f32_to_f16(px[2]));
                    out.push(f32_to_f16(px[3]));
                }
            }
        }
    }

    /// Read a raw texel value at `(tx, ty)`.
    pub fn texel(&self, tx: u32, ty: u32) -> [f32; 4] {
        let idx = (ty as usize) * (self.tex_size[0] as usize) + tx as usize;
        self.accum.get(idx).copied().unwrap_or([0.0; 4])
    }

    /// Sample the lightmap at arbitrary world lepton coordinates using the
    /// exact bilinear UV mapping evaluated by the GPU shaders.
    pub fn sample_bilinear(&self, lx: f32, ly: f32) -> [f32; 4] {
        let u = (lx * self.texels_per_lepton() + 0.5) * self.inv_size()[0];
        let v = (ly * self.texels_per_lepton() + 0.5) * self.inv_size()[1];
        if u < 0.0 || v < 0.0 || u > 1.0 || v > 1.0 {
            return [0.0; 4];
        }
        let fx = (u * self.tex_size[0] as f32 - 0.5).clamp(0.0, (self.tex_size[0] - 1) as f32);
        let fy = (v * self.tex_size[1] as f32 - 0.5).clamp(0.0, (self.tex_size[1] - 1) as f32);
        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = (x0 + 1).min(self.tex_size[0] - 1);
        let y1 = (y0 + 1).min(self.tex_size[1] - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let c00 = self.texel(x0, y0);
        let c10 = self.texel(x1, y0);
        let c01 = self.texel(x0, y1);
        let c11 = self.texel(x1, y1);
        std::array::from_fn(|k| {
            let top = c00[k] + (c10[k] - c00[k]) * tx;
            let bot = c01[k] + (c11[k] - c01[k]) * tx;
            top + (bot - top) * ty
        })
    }
}

/// GPU-backed smooth sub-cell lepton lightmap owned by the presentation layer.
pub struct SmoothLightmap {
    grid: Option<SmoothLightmapGrid>,
    texture: Option<wgpu::Texture>,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    params: SmoothLightParams,
    applied_revision: u64,
    upload_scratch: Vec<u16>,
    generation: u64,
    /// Monotonic token incremented whenever `self.view` is recreated so
    /// `BatchRenderer::bind_smooth_lightmap` knows to rebuild bind group 0.
    view_id: u64,
}

impl SmoothLightmap {
    /// Create an initially disabled lightmap backed by a 1×1 neutral texture.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let neutral = neutral_gpu_source(device, queue);
        Self {
            grid: None,
            texture: None,
            view: neutral.view,
            sampler: neutral.sampler,
            uniform: neutral.uniform,
            params: SmoothLightParams::default(),
            applied_revision: u64::MAX,
            upload_scratch: Vec::new(),
            generation: 0,
            view_id: 1,
        }
    }

    /// Monotonic generation bumped whenever lightmap texels or parameters change
    /// (used to invalidate cached terrain pictures).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Unique identifier of the active texture view so bind-group caches can
    /// detect reallocation cheaply without texture-view comparison churn.
    pub fn view_id(&self) -> u64 {
        self.view_id
    }

    pub fn is_enabled(&self) -> bool {
        self.params.enabled > 0.5
    }

    pub fn gpu_source(&self) -> (&wgpu::TextureView, &wgpu::Sampler, &wgpu::Buffer, u64) {
        (&self.view, &self.sampler, &self.uniform, self.view_id)
    }

    /// Synchronize GPU texture and parameters with current lighting state.
    ///
    /// Does zero allocation and zero rasterization work when `enabled` is
    /// false, and zero texture uploads on steady/panning frames when
    /// `source_revision` has not changed.
    #[allow(clippy::too_many_arguments)]
    pub fn sync<'a, I>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enabled: bool,
        map_cells: [u16; 2],
        scenario_rgb: [f32; 3],
        scheme_rgb: [f32; 3],
        override_mode: bool,
        source_revision: u64,
        lights: impl FnOnce() -> I,
    ) where
        I: IntoIterator<Item = &'a PointLight>,
    {
        if !enabled {
            let next_params = SmoothLightParams::default();
            if self.params != next_params {
                self.params = next_params;
                queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.params));
                self.generation = self.generation.wrapping_add(1);
            }
            return;
        }

        let max_dim = device.limits().max_texture_dimension_2d;
        let needs_alloc = self
            .grid
            .as_ref()
            .is_none_or(|g| g.map_cells() != map_cells);
        let mut full_upload = false;
        if needs_alloc {
            let grid = SmoothLightmapGrid::new(map_cells, max_dim);
            let tex_size = grid.tex_size();
            let zero_bytes = vec![0u8; (tex_size[0] as usize) * (tex_size[1] as usize) * 8];
            let texture = create_lightmap_texture(device, queue, tex_size, &zero_bytes);
            self.view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.texture = Some(texture);
            self.grid = Some(grid);
            self.applied_revision = u64::MAX;
            self.view_id = self.view_id.wrapping_add(1);
            full_upload = true;
            self.generation = self.generation.wrapping_add(1);
        }

        if let (Some(grid), Some(texture)) = (self.grid.as_mut(), self.texture.as_ref()) {
            if full_upload || self.applied_revision != source_revision {
                let dirty = grid.update(lights());
                self.applied_revision = source_revision;
                if let Some(rect) = dirty {
                    grid.pack_rect_f16(rect, &mut self.upload_scratch);
                    let [x0, y0, x1, y1] = rect;
                    let dirty_w = x1 - x0 + 1;
                    let dirty_h = y1 - y0 + 1;
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        bytemuck::cast_slice(&self.upload_scratch),
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(dirty_w * 8),
                            rows_per_image: Some(dirty_h),
                        },
                        wgpu::Extent3d {
                            width: dirty_w,
                            height: dirty_h,
                            depth_or_array_layers: 1,
                        },
                    );
                    self.generation = self.generation.wrapping_add(1);
                }
            }

            let next_params = SmoothLightParams {
                enabled: 1.0,
                texels_per_lepton: grid.texels_per_lepton(),
                inv_size: grid.inv_size(),
                scenario_rgb,
                override_mode: if override_mode { 1.0 } else { 0.0 },
                scheme_rgb,
                _pad: 0.0,
            };
            if self.params != next_params {
                self.params = next_params;
                queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.params));
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn f16_to_f32(bits: u16) -> f32 {
        let sign = ((bits & 0x8000) as u32) << 16;
        let exp = ((bits >> 10) & 0x1F) as i32;
        let mant = (bits & 0x03FF) as u32;
        if exp == 0 {
            if mant == 0 {
                return f32::from_bits(sign);
            }
            let val = (mant as f32) * 2.0f32.powi(-24);
            return if sign != 0 { -val } else { val };
        }
        if exp == 31 {
            return f32::NAN;
        }
        let f32_exp = ((exp - 15 + 127) as u32) << 23;
        f32::from_bits(sign | f32_exp | (mant << 13))
    }

    #[test]
    fn f32_to_f16_preserves_signed_positive_negative_and_small_values() {
        let cases = [
            0.0f32, -0.0, 1.0, -1.0, 0.5, -0.5, 0.01, -0.15, 0.2, 1.5, -1.5, 2.0, 10.25, -501.0,
            1e-5, -1e-5, 0.00006103515625, // smallest positive normal f16
        ];
        for &v in &cases {
            let h = f32_to_f16(v);
            let round = f16_to_f32(h);
            let tol = (v.abs() * 1e-3).max(1e-6);
            assert!(
                (round - v).abs() <= tol,
                "f16 mismatch for {v}: got {round} (0x{h:04x})"
            );
        }
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(1.0), 0x3C00);
        assert_eq!(f32_to_f16(-1.0), 0xBC00);
        assert_eq!(f32_to_f16(2.0), 0x4000);
        assert_eq!(f32_to_f16(-0.5), 0xB800);
        assert_eq!(f32_to_f16(f32::NAN), 0x0000);
        assert_eq!(f32_to_f16(f32::INFINITY), 0x0000);
        // Out-of-range finite values clamp safely below f16 Inf.
        assert!(f16_to_f32(f32_to_f16(100_000.0)).is_finite());
        assert!(f16_to_f32(f32_to_f16(-100_000.0)).is_finite());
    }

    #[test]
    fn subcell_resolution_picks_highest_power_of_two_within_cap() {
        assert_eq!(choose_subcells([100, 100], 8192), 8);
        assert_eq!(choose_subcells([256, 256], 8192), 8);
        assert_eq!(choose_subcells([257, 256], 8192), 4);
        assert_eq!(choose_subcells([512, 512], 8192), 4);
        assert_eq!(choose_subcells([256, 256], 1024), 4);
        assert_eq!(choose_subcells([256, 256], 512), 2);
    }

    #[test]
    fn all_four_light_types_accumulate_smoothly_and_dirty_rect_matches_full_rebuild() {
        let positive = PointLight {
            center_x: 10 * 256 + 128,
            center_y: 10 * 256 + 128,
            radius_leptons: 1024,
            intensity: 200,
            tint: [50, 50, 10],
            active: true,
            detail: true,
        };
        let colored = PointLight {
            center_x: 12 * 256 + 128,
            center_y: 10 * 256 + 128,
            radius_leptons: 1024,
            intensity: 10,
            tint: [1500, 10, 10],
            active: true,
            detail: true,
        };
        let dark_post = PointLight {
            center_x: 20 * 256 + 128,
            center_y: 10 * 256 + 128,
            radius_leptons: 1024,
            intensity: -150,
            tint: [-1500, 10, 10],
            active: true,
            detail: true,
        };
        let radiation = PointLight {
            center_x: 10 * 256 + 128,
            center_y: 20 * 256 + 128,
            radius_leptons: 768,
            intensity: 50,
            tint: [-501, 1000, -501],
            active: true,
            detail: true,
        };

        let mut grid = SmoothLightmapGrid::new([32, 32], 2048);
        assert_eq!(grid.subcells(), 8);
        let initial = [&positive, &colored, &dark_post, &radiation];
        let dirty = grid.update(initial).expect("first update must dirty");
        assert!(dirty[2] >= dirty[0] && dirty[3] >= dirty[1]);

        // Positive lamp center + monotonic radial falloff.
        let p0 = grid.sample_bilinear(10.0 * 256.0 + 128.0, 10.0 * 256.0 + 128.0);
        let p_mid = grid.sample_bilinear(10.0 * 256.0 + 128.0 - 512.0, 10.0 * 256.0 + 128.0);
        let p_far = grid.sample_bilinear(10.0 * 256.0 + 128.0 - 1100.0, 10.0 * 256.0 + 128.0);
        assert!(p0[3] > p_mid[3] && p_mid[3] > 0.05 && p_far[3] == 0.0);
        assert!((p_mid[3] - 0.10).abs() < 0.01);

        // Colored lamp boosts red much more than green/blue.
        let c0 = grid.sample_bilinear(12.0 * 256.0 + 128.0, 10.0 * 256.0 + 128.0);
        assert!(c0[0] > 1.4 && c0[0] > c0[1] * 10.0);

        // Negative dark post produces negative intensity and negative red tint.
        let d0 = grid.sample_bilinear(20.0 * 256.0 + 128.0, 10.0 * 256.0 + 128.0);
        assert!((d0[3] - (-0.15)).abs() < 1e-4);
        assert!((d0[0] - (-1.5)).abs() < 1e-3);

        // Snow radiation produces negative R/B and positive G + intensity.
        let r0 = grid.sample_bilinear(10.0 * 256.0 + 128.0, 20.0 * 256.0 + 128.0);
        assert!((r0[0] - (-0.501)).abs() < 1e-3);
        assert!((r0[1] - 1.0).abs() < 1e-3);
        assert!((r0[2] - (-0.501)).abs() < 1e-3);
        assert!((r0[3] - 0.05).abs() < 1e-3);

        // Steady-frame no-op returns None.
        assert!(grid.update(initial).is_none());

        // Removing the colored lamp and moving radiation must match a full fresh rebuild bit-for-bit.
        let moved_rad = PointLight {
            center_x: 11 * 256 + 128,
            ..radiation
        };
        let updated_lights = [&positive, &dark_post, &moved_rad];
        assert!(grid.update(updated_lights).is_some());

        let mut fresh = SmoothLightmapGrid::new([32, 32], 2048);
        fresh.update(updated_lights);
        assert_eq!(grid.accum, fresh.accum);
    }

    #[test]
    fn constructor_default_tint_sentinel_normalizes_to_smooth_white() {
        let lamp = PointLight {
            center_x: 8 * 256 + 128,
            center_y: 8 * 256 + 128,
            radius_leptons: 1024,
            intensity: 200,
            tint: DEFAULT_WHITE_TINT_SENTINEL,
            active: true,
            detail: true,
        };
        let mut grid = SmoothLightmapGrid::new([16, 16], 2048);
        grid.update([&lamp]);
        let center = grid.sample_bilinear(8.0 * 256.0 + 128.0, 8.0 * 256.0 + 128.0);
        let half = grid.sample_bilinear(8.0 * 256.0 + 128.0 + 512.0, 8.0 * 256.0 + 128.0);
        assert!((center[0] - 1.0).abs() < 1e-4);
        assert!((half[0] - 0.5).abs() < 1e-4);
        assert!((center[3] - 0.2).abs() < 1e-4);

        // Partial `Light*Tint=` definitions normalize only the omitted sentinel
        // channel(s) without disturbing explicitly authored channels.
        let partial = PointLight {
            tint: [1500, DEFAULT_WHITE_TINT_SENTINEL[1], DEFAULT_WHITE_TINT_SENTINEL[2]],
            ..lamp
        };
        grid.update([&partial]);
        let p_center = grid.sample_bilinear(8.0 * 256.0 + 128.0, 8.0 * 256.0 + 128.0);
        let p_half = grid.sample_bilinear(8.0 * 256.0 + 128.0 + 512.0, 8.0 * 256.0 + 128.0);
        assert!((p_center[0] - 1.5).abs() < 1e-4);
        assert!((p_center[1] - 1.0).abs() < 1e-4);
        assert!((p_center[2] - 1.0).abs() < 1e-4);
        assert!((p_half[0] - 0.75).abs() < 1e-4);
        assert!((p_half[1] - 0.5).abs() < 1e-4);
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "smooth_lightmap_gpu_tests.rs"]
mod gpu_tests;
