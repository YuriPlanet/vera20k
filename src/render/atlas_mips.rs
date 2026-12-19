//! Shared block-aligned shelf layout and per-slot linear-light mipmap builder
//! for ground-layer RGBA atlases (`TileAtlas`, `OverlayAtlas`, `BridgeAtlas`).
//!
//! Each sprite/tile is placed into a slot aligned to `1 << (mip_levels - 1)`
//! (up to [`MAX_MIP_LEVELS`] = 6, covering 100% down to 3.125% zoom). Level-0
//! base RGBA stays untouched for pixel-exact 100%/zoomed-in draws, crisp
//! cutouts, and HD twin hashing, while the paired contiguous `Rgba8UnormSrgb`
//! mip chain averages covered pixels in linear light weighted by covered
//! level-0 pixel count and dilates uncovered texels strictly inside each slot
//! via wave-by-wave 8-connected BFS.

use crate::render::atlas_growth;

/// Maximum mip levels built for zoom-out filtering (levels 0..=5: 100%, 50%,
/// 25%, 12.5%, 6.25%, 3.125%).
pub const MAX_MIP_LEVELS: u32 = 6;

/// Planned block-aligned shelf layout for an RGBA atlas.
pub struct AlignedAtlasLayout {
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub slot_sizes: Vec<[u32; 2]>,
    pub placements: Vec<atlas_growth::ShelfPlacement>,
}

/// Choose the deepest mip chain (`max_mip_levels` down to 1) whose
/// block-aligned shelves fit inside `max_texture_dim` without dropping entries.
pub fn plan_aligned_atlas_layout(
    sizes: &[[u32; 2]],
    padding: u32,
    max_mip_levels: u32,
    max_texture_dim: u32,
    log_label: &str,
) -> AlignedAtlasLayout {
    let max_texture_dim = max_texture_dim.max(1);
    if sizes.is_empty() {
        return AlignedAtlasLayout {
            width: 1,
            height: 1,
            mip_levels: 1,
            slot_sizes: Vec::new(),
            placements: Vec::new(),
        };
    }
    let max_mip_levels = max_mip_levels.clamp(1, MAX_MIP_LEVELS);
    for mip_levels in (2..=max_mip_levels).rev() {
        let align = 1u32 << (mip_levels - 1);
        if max_texture_dim < align {
            continue;
        }
        let aligned_max_dim = max_texture_dim - (max_texture_dim % align);
        let mut slot_sizes = Vec::with_capacity(sizes.len());
        let mut fits_all = true;
        for &[w, h] in sizes {
            let Some(sw) = w
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))
            else {
                fits_all = false;
                break;
            };
            let Some(sh) = h
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))
            else {
                fits_all = false;
                break;
            };
            if sw > aligned_max_dim || sh > aligned_max_dim {
                fits_all = false;
                break;
            }
            slot_sizes.push([sw, sh]);
        }
        if !fits_all {
            continue;
        }
        let plan = atlas_growth::plan_initial_shelves(
            &slot_sizes,
            atlas_growth::InitialShelfPolicy {
                padding: 0,
                max_dim: aligned_max_dim,
                split_pages: false,
            },
        );
        let used_height = plan.single_page_height();
        let used_width = plan
            .placements
            .iter()
            .map(|placed| placed.origin[0] + slot_sizes[placed.index][0])
            .max()
            .unwrap_or(align);
        if plan.placements.len() == sizes.len()
            && used_width <= aligned_max_dim
            && used_height <= aligned_max_dim
        {
            return AlignedAtlasLayout {
                width: used_width.max(align),
                height: used_height.max(align),
                mip_levels,
                slot_sizes,
                placements: plan.placements,
            };
        }
    }

    // Fallback: single-level atlas with plain padding (identical to pre-mipmap layout).
    let plan = atlas_growth::plan_initial_shelves(
        sizes,
        atlas_growth::InitialShelfPolicy {
            padding,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let used_height = plan.single_page_height();
    if used_height > max_texture_dim {
        log::warn!(
            "{log_label} height {used_height} exceeds GPU limit {max_texture_dim} even at max width {}",
            plan.width
        );
    }
    AlignedAtlasLayout {
        width: plan.width.max(1),
        height: used_height.min(max_texture_dim).max(1),
        mip_levels: 1,
        slot_sizes: sizes.to_vec(),
        placements: plan.placements,
    }
}

/// Allocate one contiguous `LayerMajor` RGBA mip buffer and its per-level
/// `(start, end)` byte ranges. Returns empty buffers when `mip_levels <= 1`.
pub fn allocate_mip_chain(
    atlas_width: u32,
    atlas_height: u32,
    mip_levels: u32,
) -> (Vec<u8>, Vec<(usize, usize)>) {
    if mip_levels <= 1 {
        return (Vec::new(), Vec::new());
    }
    let mut ranges = Vec::with_capacity(mip_levels as usize);
    let mut offset = 0usize;
    for level in 0..mip_levels {
        let w = (atlas_width >> level).max(1) as usize;
        let h = (atlas_height >> level).max(1) as usize;
        let len = w * h * 4;
        ranges.push((offset, offset + len));
        offset += len;
    }
    (vec![0u8; offset], ranges)
}

/// Slice a single mip level out of a contiguous `LayerMajor` mip buffer.
#[cfg(test)]
pub fn mip_level_slice(
    mip_chain: &[u8],
    atlas_width: u32,
    atlas_height: u32,
    level: u32,
) -> &[u8] {
    let mut offset = 0usize;
    for l in 0..level {
        let w = (atlas_width >> l).max(1) as usize;
        let h = (atlas_height >> l).max(1) as usize;
        offset += w * h * 4;
    }
    let w = (atlas_width >> level).max(1) as usize;
    let h = (atlas_height >> level).max(1) as usize;
    &mip_chain[offset..offset + w * h * 4]
}

/// Target slot geometry for one sprite or tile's mipmap generation pass.
#[derive(Clone, Copy)]
pub struct SlotMipTarget {
    pub atlas_size: [u32; 2],
    pub origin: [u32; 2],
    pub slot_size: [u32; 2],
    pub mip_levels: u32,
}

/// Source RGBA sprite/tile plane handed to [`SlotMipScratch::build_slot_mips`].
pub struct SlotMipSource<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
    /// Optional per-pixel mask (`width * height`): when non-empty and at least
    /// one opaque pixel has a nonzero entry, pixels with mask == 0 are excluded
    /// from mip averages (used to omit TMP slope index-0 chroma-key filler).
    pub mip_mask: &'a [u8],
}

/// Reusable BFS buffers for per-level edge dilation.
#[derive(Default)]
struct DilationScratch {
    filled: Vec<bool>,
    queued: Vec<bool>,
    frontier: Vec<u32>,
    next_frontier: Vec<u32>,
    wave_colors: Vec<[f32; 3]>,
}

/// Reusable scratch buffers for per-slot mipmap generation and edge dilation.
#[derive(Default)]
pub struct SlotMipScratch {
    lin_levels: Vec<Vec<[f32; 3]>>,
    weight_levels: Vec<Vec<f32>>,
    dilation: DilationScratch,
}

impl SlotMipScratch {
    /// Build all mip levels (`0..target.mip_levels`) for one sprite/tile
    /// strictly within its aligned slot `[px..px+sw, py..py+sh)`.
    pub fn build_slot_mips(
        &mut self,
        source: SlotMipSource<'_>,
        target: SlotMipTarget,
        srgb: &SrgbTables,
        mip_chain: &mut [u8],
        level_ranges: &[(usize, usize)],
    ) {
        let pixel_count = (source.width as usize).saturating_mul(source.height as usize);
        let expected_rgba = pixel_count.saturating_mul(4);
        if source.width == 0 || source.height == 0 || source.rgba.len() != expected_rgba {
            return;
        }

        let levels = target.mip_levels as usize;
        if self.lin_levels.len() < levels {
            self.lin_levels.resize_with(levels, Vec::new);
            self.weight_levels.resize_with(levels, Vec::new);
        }

        let [sw, sh] = target.slot_size;
        let sw_usize = sw as usize;
        let count0 = sw_usize * (sh as usize);
        self.lin_levels[0].clear();
        self.lin_levels[0].resize(count0, [0.0; 3]);
        self.weight_levels[0].clear();
        self.weight_levels[0].resize(count0, 0.0);

        let use_mip_mask = source.mip_mask.len() == pixel_count
            && (0..pixel_count).any(|i| source.rgba[i * 4 + 3] > 0 && source.mip_mask[i] != 0);

        let mut any_covered = false;
        let tw = source.width as usize;
        let th = source.height as usize;
        for y in 0..th {
            for x in 0..tw {
                let p_idx = y * tw + x;
                let src = p_idx * 4;
                let a = source.rgba[src + 3];
                let covered = a > 0 && (!use_mip_mask || source.mip_mask[p_idx] != 0);
                if covered {
                    any_covered = true;
                    let dst = y * sw_usize + x;
                    self.lin_levels[0][dst] = [
                        srgb.decode[usize::from(source.rgba[src])],
                        srgb.decode[usize::from(source.rgba[src + 1])],
                        srgb.decode[usize::from(source.rgba[src + 2])],
                    ];
                    self.weight_levels[0][dst] = f32::from(a) / 255.0;
                }
            }
        }

        if !any_covered {
            return;
        }

        // Downsample levels 1..mip_levels strictly from covered pixels (before
        // dilating level 0) so transparent corners never bias mip averages.
        for level in 1..levels {
            let prev_w = (sw >> (level - 1)) as usize;
            let cur_w = (sw >> level) as usize;
            let cur_h = (sh >> level) as usize;
            let cur_count = cur_w * cur_h;

            let (head, tail) = self.lin_levels.split_at_mut(level);
            let prev_lin = &head[level - 1];
            let cur_lin = &mut tail[0];
            let (w_head, w_tail) = self.weight_levels.split_at_mut(level);
            let prev_weight = &w_head[level - 1];
            let cur_weight = &mut w_tail[0];

            cur_lin.clear();
            cur_lin.resize(cur_count, [0.0; 3]);
            cur_weight.clear();
            cur_weight.resize(cur_count, 0.0);

            for y in 0..cur_h {
                let sy0 = (y * 2) * prev_w;
                let sy1 = (y * 2 + 1) * prev_w;
                for x in 0..cur_w {
                    let sx0 = x * 2;
                    let sx1 = sx0 + 1;
                    let children = [sy0 + sx0, sy0 + sx1, sy1 + sx0, sy1 + sx1];
                    let mut total_w = 0.0f32;
                    let mut acc = [0.0f32; 3];
                    for idx in children {
                        let w = prev_weight[idx];
                        if w > 0.0 {
                            total_w += w;
                            let c = prev_lin[idx];
                            acc[0] += c[0] * w;
                            acc[1] += c[1] * w;
                            acc[2] += c[2] * w;
                        }
                    }
                    let dst = y * cur_w + x;
                    if total_w > 0.0 {
                        let inv = 1.0 / total_w;
                        cur_lin[dst] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                        cur_weight[dst] = total_w;
                    }
                }
            }
        }

        // Dilate uncovered texels at every level strictly within this slot,
        // then write directly into the contiguous atlas mip chain.
        for (level, &(start, end)) in level_ranges.iter().enumerate().take(levels) {
            let cur_w = sw >> level;
            let cur_h = sh >> level;
            self.dilation.dilate_uncovered(
                &mut self.lin_levels[level],
                &self.weight_levels[level],
                cur_w,
                cur_h,
            );

            let atlas_w = (target.atlas_size[0] >> level) as usize;
            let dst_ox = (target.origin[0] >> level) as usize;
            let dst_oy = (target.origin[1] >> level) as usize;
            let atlas_buf = &mut mip_chain[start..end];
            let cur_lin = &self.lin_levels[level];
            let cur_weight = &self.weight_levels[level];
            let cur_w_usize = cur_w as usize;
            let cur_h_usize = cur_h as usize;

            for y in 0..cur_h_usize {
                for x in 0..cur_w_usize {
                    let slot_idx = y * cur_w_usize + x;
                    let dst = ((dst_oy + y) * atlas_w + (dst_ox + x)) * 4;
                    if level == 0 && cur_weight[slot_idx] > 0.0 && x < tw && y < th {
                        let src = (y * tw + x) * 4;
                        atlas_buf[dst] = source.rgba[src];
                        atlas_buf[dst + 1] = source.rgba[src + 1];
                        atlas_buf[dst + 2] = source.rgba[src + 2];
                        atlas_buf[dst + 3] = 255;
                    } else {
                        let c = cur_lin[slot_idx];
                        atlas_buf[dst] = srgb.encode_u8(c[0]);
                        atlas_buf[dst + 1] = srgb.encode_u8(c[1]);
                        atlas_buf[dst + 2] = srgb.encode_u8(c[2]);
                        atlas_buf[dst + 3] = 255;
                    }
                }
            }
        }
    }
}

impl DilationScratch {
    /// Fill every uncovered (`weight == 0`) texel inside a single slot using
    /// isotropic wave-by-wave 8-connected BFS dilation in linear light.
    fn dilate_uncovered(&mut self, lin: &mut [[f32; 3]], weight: &[f32], width: u32, height: u32) {
        let count = (width as usize) * (height as usize);
        self.filled.clear();
        self.filled.resize(count, false);
        self.queued.clear();
        self.queued.resize(count, false);
        self.frontier.clear();

        let mut uncovered_count = 0usize;
        for (i, &w) in weight.iter().enumerate() {
            if w > 0.0 {
                self.filled[i] = true;
            } else {
                uncovered_count += 1;
            }
        }
        if uncovered_count == 0 || uncovered_count == count {
            return;
        }

        let w_i = width as i32;
        let h_i = height as i32;
        const OFFSETS: [(i32, i32, f32); 8] = [
            (-1, 0, 2.0),
            (1, 0, 2.0),
            (0, -1, 2.0),
            (0, 1, 2.0),
            (-1, -1, 1.0),
            (1, -1, 1.0),
            (-1, 1, 1.0),
            (1, 1, 1.0),
        ];

        for y in 0..h_i {
            for x in 0..w_i {
                let idx = (y * w_i + x) as usize;
                if !self.filled[idx] {
                    continue;
                }
                for &(dx, dy, _) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if !self.filled[nidx] && !self.queued[nidx] {
                            self.queued[nidx] = true;
                            self.frontier.push(nidx as u32);
                        }
                    }
                }
            }
        }

        while !self.frontier.is_empty() {
            self.wave_colors.clear();
            self.wave_colors.reserve(self.frontier.len());
            for &raw_idx in &self.frontier {
                let idx = raw_idx as i32;
                let x = idx % w_i;
                let y = idx / w_i;
                let mut sum = [0.0f32; 3];
                let mut total_w = 0.0f32;
                for &(dx, dy, nw) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if self.filled[nidx] {
                            let c = lin[nidx];
                            sum[0] += c[0] * nw;
                            sum[1] += c[1] * nw;
                            sum[2] += c[2] * nw;
                            total_w += nw;
                        }
                    }
                }
                let inv = if total_w > 0.0 { 1.0 / total_w } else { 0.0 };
                self.wave_colors
                    .push([sum[0] * inv, sum[1] * inv, sum[2] * inv]);
            }

            for (&raw_idx, &color) in self.frontier.iter().zip(self.wave_colors.iter()) {
                let idx = raw_idx as usize;
                lin[idx] = color;
                self.filled[idx] = true;
            }

            self.next_frontier.clear();
            for &raw_idx in &self.frontier {
                let idx = raw_idx as i32;
                let x = idx % w_i;
                let y = idx / w_i;
                for &(dx, dy, _) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if !self.filled[nidx] && !self.queued[nidx] {
                            self.queued[nidx] = true;
                            self.next_frontier.push(nidx as u32);
                        }
                    }
                }
            }
            std::mem::swap(&mut self.frontier, &mut self.next_frontier);
        }
    }
}

/// Precomputed sRGB decode and sqrt-indexed linear-to-sRGB encode tables.
/// Indexing by `sqrt(linear)` spreads resolution uniformly across dark tones
/// where `c^(1/2.4)` has its steepest slope, keeping encode error below 1/25
/// of an sRGB step while avoiding per-texel `powf()` calls during atlas load.
pub struct SrgbTables {
    pub decode: [f32; 256],
    encode_sqrt: Box<[u8; 4096]>,
}

impl SrgbTables {
    pub fn new() -> Self {
        let decode = std::array::from_fn(|i| srgb_decode_channel(i as f32 / 255.0));
        let mut encode_sqrt = Box::new([0u8; 4096]);
        for (i, slot) in encode_sqrt.iter_mut().enumerate() {
            let u = i as f32 / 4095.0;
            *slot = linear_to_srgb_u8(u * u);
        }
        Self {
            decode,
            encode_sqrt,
        }
    }

    #[inline]
    pub fn encode_u8(&self, linear: f32) -> u8 {
        let idx = (linear.clamp(0.0, 1.0).sqrt() * 4095.0 + 0.5) as usize;
        self.encode_sqrt[idx.min(4095)]
    }
}

/// IEC 61966-2-1 sRGB decode matching `palette_light.wgsl::srgb_decode`.
pub fn srgb_decode_channel(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// IEC 61966-2-1 sRGB encode matching `palette_light.wgsl::srgb_encode`.
pub fn srgb_encode_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub fn linear_to_srgb_u8(c: f32) -> u8 {
    (srgb_encode_channel(c) * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn empty_and_extreme_mip_requests_return_valid_layouts() {
        let empty = plan_aligned_atlas_layout(&[], 1, MAX_MIP_LEVELS, 4096, "test-empty");
        assert_eq!((empty.width, empty.height, empty.mip_levels), (1, 1, 1));
        assert!(empty.placements.is_empty());

        // Clamps oversized max_mip_levels safely without shift overflow.
        let clamped = plan_aligned_atlas_layout(&[[37, 29]], 1, 64, 4096, "test-clamp");
        assert_eq!(clamped.mip_levels, MAX_MIP_LEVELS);
        let align = 1u32 << (MAX_MIP_LEVELS - 1);
        assert_eq!(clamped.width % align, 0);
        assert_eq!(clamped.height % align, 0);

        // Zero max_mip_levels falls back cleanly to single-level layout.
        let single = plan_aligned_atlas_layout(&[[0, 0], [13, 7]], 1, 0, 4096, "test-zero");
        assert_eq!(single.mip_levels, 1);
        assert_eq!(single.placements.len(), 2);
    }
}
