//! Shared block-aligned shelf layout and per-slot linear-light mipmap builder
//! for ground-layer RGBA atlases (`TileAtlas`, `OverlayAtlas`, `BridgeAtlas`).
//!
//! Each mipped sprite/tile is placed into a slot aligned to `1 << (mip_levels - 1)`
//! (up to [`MAX_MIP_LEVELS`] = 6, covering 100% down to 3.125% zoom), while
//! optional non-mipped entries (such as shadow stencils) pack tightly underneath
//! in a plain-padded band. Level-0 base RGBA stays untouched for pixel-exact
//! 100%/zoomed-in draws, crisp cutouts, and HD twin hashing, while the paired
//! contiguous `Rgba8UnormSrgb` mip chain downsamples covered pixels in linear
//! light using an anti-ringing symmetric-pair gated separable Lanczos-2 filter
//! (falling back to exact coverage-weighted averaging at partial/non-uniform
//! edges) and dilates uncovered texels strictly inside each slot via
//! wave-by-wave 8-connected BFS.

use crate::render::atlas_growth;

/// Maximum mip levels built for zoom-out filtering (levels 0..=5: 100%, 50%,
/// 25%, 12.5%, 6.25%, 3.125%).
pub const MAX_MIP_LEVELS: u32 = 6;

/// Normalized 2x-decimation Lanczos-2 half-kernel weights at source offsets
/// `dx = +-0.5, +-1.5, +-2.5, +-3.5` (window `u = dx / 2` in `[-2, 2]`).
/// Exact `f32` sum: `2.0 * (W0 + W1 + W2 + W3) == 1.0`.
const LANCZOS2_HALF_WEIGHTS: [f32; 4] = [
    0.434_303_28,   // dx = +-0.5  (u = +-0.25)
    0.116_500_095,  // dx = +-1.5  (u = +-0.75)
    -0.041_940_033, // dx = +-2.5  (u = +-1.25)
    -0.008_863_332, // dx = +-3.5  (u = +-1.75)
];

/// Relative coverage-weight tolerance for treating two source texels as equally
/// covered (`1e-4` catches even a single uncovered level-0 pixel inside a 32x32
/// level-5 block while tolerating floating-point sum rounding).
const UNIFORM_WEIGHT_REL_TOL: f32 = 1e-4;

/// Configuration for [`plan_atlas_layout`].
#[derive(Clone, Copy)]
pub struct AtlasLayoutOptions<'a> {
    /// Gap (pixels) between level-0 sprites/tiles to prevent neighbour bleed.
    pub padding: u32,
    /// Deepest mip chain to attempt (`1..=MAX_MIP_LEVELS`).
    pub max_mip_levels: u32,
    /// GPU texture dimension limit (`max_texture_dimension_2d`).
    pub max_texture_dim: u32,
    /// When true, prefer layouts fitting within `max_texture_dim / 2` (stepping
    /// mip levels down, or to single-level if needed) so a 2x HD twin
    /// (`RgbaTwin`) stays within the GPU texture limit. If even a single-level
    /// atlas exceeds `max_texture_dim / 2`, fall back to full `max_texture_dim`
    /// with mipmaps rather than losing both.
    pub preserve_hd_headroom: bool,
    /// Optional per-entry mask (`sizes.len()`) marking which entries receive
    /// mipmaps. When `Some`, mipped entries are block-aligned in an upper band
    /// (`y in [0..mipped_band_h)`) and non-mipped entries (such as shadow
    /// stencils) pack tightly with plain `padding` underneath.
    pub needs_mips: Option<&'a [bool]>,
    /// Label used in diagnostic log messages.
    pub log_label: &'a str,
}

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
#[cfg(test)]
pub fn plan_aligned_atlas_layout(
    sizes: &[[u32; 2]],
    padding: u32,
    max_mip_levels: u32,
    max_texture_dim: u32,
    log_label: &str,
) -> AlignedAtlasLayout {
    plan_atlas_layout(
        sizes,
        AtlasLayoutOptions {
            padding,
            max_mip_levels,
            max_texture_dim,
            preserve_hd_headroom: false,
            needs_mips: None,
            log_label,
        },
    )
}

/// Plan a block-aligned (or two-band mipped + plain-padded) shelf layout for an
/// RGBA atlas under GPU texture-dimension and optional 2x HD-twin constraints.
pub fn plan_atlas_layout(
    sizes: &[[u32; 2]],
    opts: AtlasLayoutOptions<'_>,
) -> AlignedAtlasLayout {
    let max_texture_dim = opts.max_texture_dim.max(1);
    if sizes.is_empty() {
        return AlignedAtlasLayout {
            width: 1,
            height: 1,
            mip_levels: 1,
            slot_sizes: Vec::new(),
            placements: Vec::new(),
        };
    }

    let mut effective_max_mip_levels = opts.max_mip_levels.clamp(1, MAX_MIP_LEVELS);
    if let Some(mask) = opts.needs_mips {
        debug_assert_eq!(mask.len(), sizes.len());
        let any_mipped = (0..sizes.len()).any(|i| mask.get(i).copied().unwrap_or(true));
        if !any_mipped {
            effective_max_mip_levels = 1;
        }
    }

    if opts.preserve_hd_headroom {
        let hd_limit = max_texture_dim / 2;
        if hd_limit >= 1 {
            for mip_levels in (2..=effective_max_mip_levels).rev() {
                if let Some(layout) =
                    try_aligned_layout(sizes, opts.padding, mip_levels, hd_limit, opts.needs_mips)
                {
                    return layout;
                }
            }
            if let Some(layout) = try_single_level_fit(sizes, opts.padding, hd_limit) {
                if effective_max_mip_levels > 1 {
                    log::info!(
                        "{}: keeping single-level layout ({}x{}) to preserve 2x HD twin headroom (<= {} px)",
                        opts.log_label,
                        layout.width,
                        layout.height,
                        hd_limit,
                    );
                }
                return layout;
            }
        }
    }

    for mip_levels in (2..=effective_max_mip_levels).rev() {
        if let Some(layout) = try_aligned_layout(
            sizes,
            opts.padding,
            mip_levels,
            max_texture_dim,
            opts.needs_mips,
        ) {
            return layout;
        }
    }

    // Fallback: single-level atlas with plain padding (identical to pre-mipmap layout).
    let plan = atlas_growth::plan_initial_shelves(
        sizes,
        atlas_growth::InitialShelfPolicy {
            padding: opts.padding,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let used_height = plan.single_page_height();
    if used_height > max_texture_dim {
        log::warn!(
            "{} height {used_height} exceeds GPU limit {max_texture_dim} even at max width {}",
            opts.log_label,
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

fn try_single_level_fit(
    sizes: &[[u32; 2]],
    padding: u32,
    dim_limit: u32,
) -> Option<AlignedAtlasLayout> {
    // Reject oversized entries before calling `plan_initial_shelves` so a
    // failed HD-headroom probe does not emit a spurious "left out" warning.
    if sizes.iter().any(|&[w, h]| w > dim_limit || h > dim_limit) {
        return None;
    }
    let plan = atlas_growth::plan_initial_shelves(
        sizes,
        atlas_growth::InitialShelfPolicy {
            padding,
            max_dim: dim_limit,
            split_pages: false,
        },
    );
    let width = plan.width.max(1);
    let height = plan.single_page_height().max(1);
    if plan.placements.len() == sizes.len() && width <= dim_limit && height <= dim_limit {
        Some(AlignedAtlasLayout {
            width,
            height,
            mip_levels: 1,
            slot_sizes: sizes.to_vec(),
            placements: plan.placements,
        })
    } else {
        None
    }
}

fn try_aligned_layout(
    sizes: &[[u32; 2]],
    padding: u32,
    mip_levels: u32,
    dim_limit: u32,
    needs_mips: Option<&[bool]>,
) -> Option<AlignedAtlasLayout> {
    let align = 1u32 << (mip_levels - 1);
    if dim_limit < align {
        return None;
    }
    let aligned_max_dim = dim_limit - (dim_limit % align);

    let has_plain =
        needs_mips.is_some_and(|mask| (0..sizes.len()).any(|i| !mask.get(i).copied().unwrap_or(true)));
    if !has_plain {
        let mut slot_sizes = Vec::with_capacity(sizes.len());
        for &[w, h] in sizes {
            let sw = w
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))?;
            let sh = h
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))?;
            if sw > aligned_max_dim || sh > aligned_max_dim {
                return None;
            }
            slot_sizes.push([sw, sh]);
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
            return Some(AlignedAtlasLayout {
                width: used_width.max(align),
                height: used_height.max(align),
                mip_levels,
                slot_sizes,
                placements: plan.placements,
            });
        }
        return None;
    }

    // Two-band shelf layout: block-aligned mipped entries on top
    // (`y in [0..mipped_h)` where `mipped_h % align == 0`), followed by tightly
    // packed plain-padded non-mipped entries underneath.
    let mask = needs_mips.expect("has_plain requires needs_mips");
    let mut slot_sizes = Vec::with_capacity(sizes.len());
    let mut mipped_order = Vec::new();
    let mut plain_order = Vec::new();
    let mut combined_area: u64 = 0;
    let mut widest = align;

    for (i, &[w, h]) in sizes.iter().enumerate() {
        if mask.get(i).copied().unwrap_or(true) {
            let sw = w
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))?;
            let sh = h
                .checked_add(padding)
                .and_then(|v| v.checked_next_multiple_of(align))?;
            if sw > aligned_max_dim || sh > aligned_max_dim {
                return None;
            }
            slot_sizes.push([sw, sh]);
            mipped_order.push(i);
            combined_area = combined_area.saturating_add(u64::from(sw) * u64::from(sh));
            widest = widest.max(sw);
        } else {
            if w > aligned_max_dim
                || h > aligned_max_dim
                || w.checked_add(padding).is_none()
                || h.checked_add(padding).is_none()
            {
                return None;
            }
            slot_sizes.push([w, h]);
            plain_order.push(i);
            let pw = u64::from(w) + u64::from(padding);
            let ph = u64::from(h) + u64::from(padding);
            combined_area = combined_area.saturating_add(pw * ph);
            widest = widest.max(w);
        }
    }

    // Preserve caller order on equal-height ties for deterministic layouts.
    mipped_order.sort_by(|&a, &b| slot_sizes[b][1].cmp(&slot_sizes[a][1]));
    plain_order.sort_by(|&a, &b| slot_sizes[b][1].cmp(&slot_sizes[a][1]));

    let raw_width = ((combined_area as f64).sqrt().ceil() as u32)
        .max(64u32.min(aligned_max_dim))
        .max(widest)
        .min(aligned_max_dim);
    let mut width = raw_width
        .checked_next_multiple_of(align)
        .unwrap_or(aligned_max_dim)
        .min(aligned_max_dim)
        .max(align);

    let measure_height = |page_width: u32| -> Option<u32> {
        let mut mipped_cursor = atlas_growth::ShelfCursor::with_padding(page_width, u32::MAX, 0);
        for &idx in &mipped_order {
            let [sw, sh] = slot_sizes[idx];
            mipped_cursor.place(sw, sh)?;
        }
        let mipped_h = mipped_cursor.used_height();
        let mut plain_cursor =
            atlas_growth::ShelfCursor::with_padding(page_width, u32::MAX, padding);
        for &idx in &plain_order {
            let [pw, ph] = slot_sizes[idx];
            plain_cursor.place(pw, ph)?;
        }
        let total_h = mipped_h.checked_add(plain_cursor.used_height())?;
        total_h.max(align).checked_next_multiple_of(align)
    };

    while width < aligned_max_dim {
        match measure_height(width) {
            Some(h) if h <= aligned_max_dim => break,
            _ => width = width.saturating_mul(2).min(aligned_max_dim),
        }
    }

    let mut placements = Vec::with_capacity(sizes.len());
    let mut max_x = 0u32;
    let mut mipped_cursor = atlas_growth::ShelfCursor::with_padding(width, u32::MAX, 0);
    for &idx in &mipped_order {
        let [sw, sh] = slot_sizes[idx];
        let origin = mipped_cursor.place(sw, sh)?;
        max_x = max_x.max(origin[0].checked_add(sw)?);
        placements.push(atlas_growth::ShelfPlacement {
            index: idx,
            page: 0,
            origin,
        });
    }
    let mipped_h = mipped_cursor.used_height();
    debug_assert_eq!(mipped_h % align, 0);

    let mut plain_cursor = atlas_growth::ShelfCursor::with_padding(width, u32::MAX, padding);
    for &idx in &plain_order {
        let [pw, ph] = slot_sizes[idx];
        let origin = plain_cursor.place(pw, ph)?;
        let y = mipped_h.checked_add(origin[1])?;
        max_x = max_x.max(origin[0].checked_add(pw)?);
        placements.push(atlas_growth::ShelfPlacement {
            index: idx,
            page: 0,
            origin: [origin[0], y],
        });
    }

    let total_h = mipped_h.checked_add(plain_cursor.used_height())?;
    let atlas_w = max_x.max(align).checked_next_multiple_of(align)?;
    let atlas_h = total_h.max(align).checked_next_multiple_of(align)?;
    if placements.len() == sizes.len() && atlas_w <= aligned_max_dim && atlas_h <= aligned_max_dim {
        Some(AlignedAtlasLayout {
            width: atlas_w,
            height: atlas_h,
            mip_levels,
            slot_sizes,
            placements,
        })
    } else {
        None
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
    /// Intermediate horizontal-pass buffers (`cur_w * prev_h`) for separable
    /// Lanczos-2 downsampling.
    tmp_lin: Vec<[f32; 3]>,
    tmp_weight: Vec<f32>,
    tmp_uniform: Vec<bool>,
    dilation: DilationScratch,
}

/// Downsample one 2x-decimated 1D output tap at `d` (`0..src_len / 2`).
///
/// When both core source texels (`2*d`, `2*d + 1`) are uniformly covered
/// (equal coverage weight and `uniform == true`), expands contiguous symmetric
/// Lanczos-2 pairs (`2, 4, 6, or 8` taps) and clamps the result per channel to
/// the positive inner 4-tap range `{2*d - 1 ..= 2*d + 2}` to prevent ringing
/// overshoot. At partially covered or non-uniform boundaries, falls back to the
/// exact coverage-weighted 2-tap mean so area weighting is preserved.
#[inline]
fn downsample_tap_1d(
    lin: &[[f32; 3]],
    weight: &[f32],
    uniform: Option<&[bool]>,
    base: usize,
    stride: usize,
    src_len: usize,
    d: usize,
) -> ([f32; 3], f32, bool) {
    let s0 = d * 2;
    let s1 = s0 + 1;
    let i0 = base + s0 * stride;
    let i1 = base + s1 * stride;
    let w0 = weight[i0];
    let w1 = weight[i1];
    let total_w = w0 + w1;
    if total_w <= 0.0 {
        return ([0.0; 3], 0.0, false);
    }

    let u0 = uniform.is_none_or(|u| u[i0]);
    let u1 = uniform.is_none_or(|u| u[i1]);
    let tol = w0 * UNIFORM_WEIGHT_REL_TOL;
    if !(u0 && u1 && w0 > 0.0 && w1 > 0.0 && (w0 - w1).abs() <= tol) {
        let c0 = lin[i0];
        let c1 = lin[i1];
        let inv = 1.0 / total_w;
        return (
            [
                (c0[0] * w0 + c1[0] * w1) * inv,
                (c0[1] * w0 + c1[1] * w1) * inv,
                (c0[2] * w0 + c1[2] * w1) * inv,
            ],
            total_w,
            false,
        );
    }

    let c0 = lin[i0];
    let c1 = lin[i1];
    let kw0 = LANCZOS2_HALF_WEIGHTS[0];
    let mut acc = [
        kw0 * (c0[0] + c1[0]),
        kw0 * (c0[1] + c1[1]),
        kw0 * (c0[2] + c1[2]),
    ];
    let mut ksum = 2.0 * kw0;
    let mut lo = [c0[0].min(c1[0]), c0[1].min(c1[1]), c0[2].min(c1[2])];
    let mut hi = [c0[0].max(c1[0]), c0[1].max(c1[1]), c0[2].max(c1[2])];

    for (p, &kwp) in LANCZOS2_HALF_WEIGHTS.iter().enumerate().skip(1) {
        if s0 < p || s1 + p >= src_len {
            break;
        }
        let ia = base + (s0 - p) * stride;
        let ib = base + (s1 + p) * stride;
        let ua = uniform.is_none_or(|u| u[ia]);
        let ub = uniform.is_none_or(|u| u[ib]);
        if !(ua && ub && (weight[ia] - w0).abs() <= tol && (weight[ib] - w0).abs() <= tol) {
            break;
        }
        let ca = lin[ia];
        let cb = lin[ib];
        acc[0] += kwp * (ca[0] + cb[0]);
        acc[1] += kwp * (ca[1] + cb[1]);
        acc[2] += kwp * (ca[2] + cb[2]);
        ksum += 2.0 * kwp;
        if p == 1 {
            for ch in 0..3 {
                lo[ch] = lo[ch].min(ca[ch]).min(cb[ch]);
                hi[ch] = hi[ch].max(ca[ch]).max(cb[ch]);
            }
        }
    }

    let inv_k = 1.0 / ksum;
    (
        [
            (acc[0] * inv_k).clamp(lo[0], hi[0]),
            (acc[1] * inv_k).clamp(lo[1], hi[1]),
            (acc[2] * inv_k).clamp(lo[2], hi[2]),
        ],
        total_w,
        true,
    )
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
        // dilating level 0) via separable symmetric-pair gated anti-ringing
        // Lanczos-2 in linear light, so transparent corners never bias mip
        // averages while roads, planks, cliffs, and ore stay sharp and clean.
        for level in 1..levels {
            let prev_w = (sw >> (level - 1)) as usize;
            let prev_h = (sh >> (level - 1)) as usize;
            let cur_w = (sw >> level) as usize;
            let cur_h = (sh >> level) as usize;
            if cur_w == 0 || cur_h == 0 {
                self.lin_levels[level].clear();
                self.weight_levels[level].clear();
                continue;
            }
            debug_assert_eq!(prev_w, cur_w * 2);
            debug_assert_eq!(prev_h, cur_h * 2);
            let tmp_count = cur_w * prev_h;
            let cur_count = cur_w * cur_h;

            let (head, tail) = self.lin_levels.split_at_mut(level);
            let prev_lin = &head[level - 1];
            let cur_lin = &mut tail[0];
            let (w_head, w_tail) = self.weight_levels.split_at_mut(level);
            let prev_weight = &w_head[level - 1];
            let cur_weight = &mut w_tail[0];

            self.tmp_lin.clear();
            self.tmp_lin.resize(tmp_count, [0.0; 3]);
            self.tmp_weight.clear();
            self.tmp_weight.resize(tmp_count, 0.0);
            self.tmp_uniform.clear();
            self.tmp_uniform.resize(tmp_count, false);

            // Horizontal pass: `(prev_w, prev_h) -> (cur_w, prev_h)`.
            for y in 0..prev_h {
                let src_row = y * prev_w;
                let dst_row = y * cur_w;
                for x in 0..cur_w {
                    let (c, w, u) =
                        downsample_tap_1d(prev_lin, prev_weight, None, src_row, 1, prev_w, x);
                    let dst = dst_row + x;
                    self.tmp_lin[dst] = c;
                    self.tmp_weight[dst] = w;
                    self.tmp_uniform[dst] = u;
                }
            }

            cur_lin.clear();
            cur_lin.resize(cur_count, [0.0; 3]);
            cur_weight.clear();
            cur_weight.resize(cur_count, 0.0);

            // Vertical pass: `(cur_w, prev_h) -> (cur_w, cur_h)`.
            for y in 0..cur_h {
                let dst_row = y * cur_w;
                for x in 0..cur_w {
                    let (c, w, _) = downsample_tap_1d(
                        &self.tmp_lin,
                        &self.tmp_weight,
                        Some(&self.tmp_uniform),
                        x,
                        cur_w,
                        prev_h,
                        y,
                    );
                    let dst = dst_row + x;
                    cur_lin[dst] = c;
                    cur_weight[dst] = w;
                }
            }
        }

        // Dilate uncovered texels at every level strictly within this slot,
        // then write directly into the contiguous atlas mip chain.
        for (level, &(start, end)) in level_ranges.iter().enumerate().take(levels) {
            let cur_w = sw >> level;
            let cur_h = sh >> level;
            if cur_w == 0 || cur_h == 0 {
                continue;
            }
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

    #[test]
    fn lanczos2_weights_are_normalized_and_preserve_solids_and_checkerboards() {
        let sum: f32 = 2.0 * LANCZOS2_HALF_WEIGHTS.iter().sum::<f32>();
        assert!((sum - 1.0).abs() <= 1e-6, "sum={sum}");

        let srgb = SrgbTables::new();
        let mut scratch = SlotMipScratch::default();

        // 60x30 isometric diamond filled with a 1-px high-contrast checkerboard
        // inside a 64x32 aligned slot: every covered texel at every mip level
        // 1..MAX_MIP_LEVELS must stay at exact linear 0.5 (sRGB 188) with zero
        // phase shift near the diagonal cutout boundary.
        let (w, h) = (60u32, 30u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let row_w = if y + 1 >= h {
                0
            } else {
                4 * (y + 1).min(h - 1 - y)
            };
            let x0 = (w.saturating_sub(row_w)) / 2;
            let x1 = x0 + row_w;
            for x in 0..w {
                if row_w > 0 && x >= x0 && x < x1 {
                    let v = if (x + y) % 2 == 0 { 255u8 } else { 0u8 };
                    rgba.extend_from_slice(&[v, v, v, 255]);
                } else {
                    rgba.extend_from_slice(&[255, 0, 255, 0]);
                }
            }
        }
        let (mut mip_chain, ranges) = allocate_mip_chain(64, 32, MAX_MIP_LEVELS);
        scratch.build_slot_mips(
            SlotMipSource {
                width: w,
                height: h,
                rgba: &rgba,
                mip_mask: &[],
            },
            SlotMipTarget {
                atlas_size: [64, 32],
                origin: [0, 0],
                slot_size: [64, 32],
                mip_levels: MAX_MIP_LEVELS,
            },
            &srgb,
            &mut mip_chain,
            &ranges,
        );
        let expected = linear_to_srgb_u8(0.5);
        assert_eq!(expected, 188);
        for level in 1..MAX_MIP_LEVELS {
            let buf = mip_level_slice(&mip_chain, 64, 32, level);
            for px in buf.as_chunks::<4>().0 {
                assert!(
                    px[0].abs_diff(expected) <= 1 && px[0] == px[1] && px[1] == px[2] && px[3] == 255,
                    "level {level}: expected neutral ~{expected}, got {px:?}"
                );
            }
        }
    }

    #[test]
    fn lanczos2_suppresses_stopband_aliasing_without_ringing_overshoot() {
        let srgb = SrgbTables::new();
        let mut scratch = SlotMipScratch::default();

        // 1. Anti-ringing on a sharp step edge and an isolated bright ore dot:
        // values must stay strictly inside [dark, bright] with zero dark halos
        // or bright overshoot across every mip level.
        let dark = 40u8;
        let bright = 220u8;
        let mut step_rgba = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..64u32 {
                let v = if x >= 32 || (x == 12 && y == 12) {
                    bright
                } else {
                    dark
                };
                step_rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (mut step_mips, ranges) = allocate_mip_chain(64, 64, MAX_MIP_LEVELS);
        scratch.build_slot_mips(
            SlotMipSource {
                width: 64,
                height: 64,
                rgba: &step_rgba,
                mip_mask: &[],
            },
            SlotMipTarget {
                atlas_size: [64, 64],
                origin: [0, 0],
                slot_size: [64, 64],
                mip_levels: MAX_MIP_LEVELS,
            },
            &srgb,
            &mut step_mips,
            &ranges,
        );
        for level in 1..MAX_MIP_LEVELS {
            for px in mip_level_slice(&step_mips, 64, 64, level).as_chunks::<4>().0 {
                assert!(
                    px[0] >= dark && px[0] <= bright,
                    "level {level}: ringing overshoot outside [{dark}, {bright}], got {}",
                    px[0]
                );
            }
        }

        // 2. Frequency response on linear cosines vs a 2x2 box reference:
        // - Stopband (f = 0.35, above Nyquist 0.25) is attenuated > 3.5x better
        //   than a 2x2 box filter.
        // - Passband (f = 0.10, road/plank detail) retains higher contrast than
        //   a 2x2 box filter.
        let measure_1d = |freq: f32| -> (f32, f32) {
            let n = 64usize;
            let lin: Vec<[f32; 3]> = (0..n)
                .map(|x| {
                    let v = 0.5 + 0.4 * (std::f32::consts::TAU * freq * x as f32).cos();
                    [v; 3]
                })
                .collect();
            let weights = vec![1.0f32; n];
            let mut lan = Vec::with_capacity(n / 2);
            let mut bx = Vec::with_capacity(n / 2);
            for d in 0..(n / 2) {
                let (c, _, _) = downsample_tap_1d(&lin, &weights, None, 0, 1, n, d);
                lan.push(c[0]);
                bx.push(0.5 * (lin[d * 2][0] + lin[d * 2 + 1][0]));
            }
            let p2p = |slice: &[f32]| -> f32 {
                let lo = slice.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = slice.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                hi - lo
            };
            // Measure strictly in the interior where the full 8-tap kernel runs.
            (p2p(&lan[4..28]), p2p(&bx[4..28]))
        };

        let (lan_stop, box_stop) = measure_1d(0.35);
        assert!(
            lan_stop * 3.5 < box_stop,
            "expected Lanczos-2 stopband p2p ({lan_stop:.4}) < box/3.5 ({:.4})",
            box_stop / 3.5
        );

        let (lan_pass, box_pass) = measure_1d(0.10);
        assert!(
            lan_pass > box_pass,
            "expected Lanczos-2 passband contrast ({lan_pass:.4}) > box ({box_pass:.4})"
        );
    }

    #[test]
    fn preserve_hd_headroom_steps_mips_down_before_exceeding_half_limit() {
        // 36 tiles of 40x30 with max_texture_dim=512 (hd_limit=256):
        // - At align=32 (6 levels): 64x32 slots -> 4/row x 9 rows = 288 > 256.
        // - At align=16 (5 levels): 48x32 slots -> 5/row x 8 rows = 256 <= 256.
        // With preserve_hd_headroom=true, step down to 5 mip levels so the 2x
        // HD twin (<= 512x512) still fits!
        let tiles_36 = vec![[40u32, 30u32]; 36];
        let hd_layout = plan_atlas_layout(
            &tiles_36,
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 512,
                preserve_hd_headroom: true,
                needs_mips: None,
                log_label: "test-hd-step",
            },
        );
        assert_eq!(hd_layout.mip_levels, 5);
        assert!(hd_layout.width <= 256 && hd_layout.height <= 256);
        assert_eq!(hd_layout.placements.len(), 36);

        // Without HD headroom, full 6 mip levels use the full 512 limit.
        let non_hd = plan_atlas_layout(
            &tiles_36,
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 512,
                preserve_hd_headroom: false,
                needs_mips: None,
                log_label: "test-no-hd",
            },
        );
        assert_eq!(non_hd.mip_levels, MAX_MIP_LEVELS);

        // Single 64x32 tile with max_texture_dim=128 (hd_limit=64):
        // 64+1=65 overflows align>=2 inside hd_limit=64, but single-level fits
        // in 64x32 <= 64, preserving the 2x HD twin!
        let tight = plan_atlas_layout(
            &[[64, 32]],
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 128,
                preserve_hd_headroom: true,
                needs_mips: None,
                log_label: "test-hd-single",
            },
        );
        assert_eq!(tight.mip_levels, 1);
        assert!(tight.width <= 64 && tight.height <= 64);

        // When even single-level exceeds hd_limit (100x32 > 64 for max=128),
        // the 2x HD twin cannot fit anyway, so fall through to full max_dim
        // with mipmaps rather than dropping both.
        let impossible_hd = plan_atlas_layout(
            &[[100, 32]],
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 128,
                preserve_hd_headroom: true,
                needs_mips: None,
                log_label: "test-hd-impossible",
            },
        );
        assert!(
            impossible_hd.mip_levels > 1,
            "expected mipmaps when HD twin cannot fit even at 1 level"
        );
        assert!(impossible_hd.width <= 128 && impossible_hd.height <= 128);
    }

    #[test]
    fn two_band_layout_packs_non_mipped_shadows_tightly_below_aligned_bodies() {
        // 4 bridge bodies (60x30) + 120 small shadow stencils (8x8) + 1 wide shadow (96x12).
        let mut sizes = vec![[60u32, 30u32]; 4];
        let mut needs_mips = vec![true; 4];
        for _ in 0..120 {
            sizes.push([8, 8]);
            needs_mips.push(false);
        }
        sizes.push([96, 12]);
        needs_mips.push(false);

        let uniform = plan_atlas_layout(
            &sizes,
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 4096,
                preserve_hd_headroom: false,
                needs_mips: None,
                log_label: "test-uniform",
            },
        );
        let two_band = plan_atlas_layout(
            &sizes,
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 4096,
                preserve_hd_headroom: false,
                needs_mips: Some(&needs_mips),
                log_label: "test-two-band",
            },
        );

        assert_eq!(two_band.mip_levels, MAX_MIP_LEVELS);
        assert_eq!(two_band.placements.len(), sizes.len());
        let align = 1u32 << (two_band.mip_levels - 1);
        assert_eq!(two_band.width % align, 0);
        assert_eq!(two_band.height % align, 0);

        let uniform_area = u64::from(uniform.width) * u64::from(uniform.height);
        let two_band_area = u64::from(two_band.width) * u64::from(two_band.height);
        assert!(
            two_band_area * 3 < uniform_area,
            "expected >3x area savings: two_band={}x{} ({two_band_area}) vs uniform={}x{} ({uniform_area})",
            two_band.width,
            two_band.height,
            uniform.width,
            uniform.height,
        );

        // Verify all mipped entries are align-aligned in the upper band, all
        // plain entries sit at or below the mipped band, and no two sprites
        // overlap (keeping >= 1px padding between sprite rectangles).
        let mut max_mipped_bottom = 0u32;
        let mut min_plain_top = u32::MAX;
        let mut rects = Vec::with_capacity(sizes.len());
        for p in &two_band.placements {
            let [w, h] = sizes[p.index];
            assert!(p.origin[0] + w <= two_band.width);
            assert!(p.origin[1] + h <= two_band.height);
            if needs_mips[p.index] {
                let [sw, sh] = two_band.slot_sizes[p.index];
                assert_eq!(p.origin[0] % align, 0);
                assert_eq!(p.origin[1] % align, 0);
                assert_eq!(sw % align, 0);
                assert_eq!(sh % align, 0);
                assert!(sw > w && sh > h);
                max_mipped_bottom = max_mipped_bottom.max(p.origin[1] + sh);
            } else {
                assert_eq!(two_band.slot_sizes[p.index], [w, h]);
                min_plain_top = min_plain_top.min(p.origin[1]);
            }
            rects.push((p.origin[0], p.origin[1], w, h));
        }
        assert!(
            min_plain_top >= max_mipped_bottom,
            "plain band top {min_plain_top} overlapped mipped band bottom {max_mipped_bottom}"
        );
        for i in 0..rects.len() {
            let (ax, ay, aw, ah) = rects[i];
            for &(bx, by, bw, bh) in &rects[i + 1..] {
                let separated =
                    ax + aw < bx || bx + bw < ax || ay + ah < by || by + bh < ay;
                assert!(
                    separated,
                    "rects ({ax},{ay},{aw},{ah}) and ({bx},{by},{bw},{bh}) lack 1px padding"
                );
            }
        }

        // Shadow-only mask automatically drops to single-level layout.
        let shadows_only = plan_atlas_layout(
            &[[8, 8], [12, 10]],
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 4096,
                preserve_hd_headroom: false,
                needs_mips: Some(&[false, false]),
                log_label: "test-shadows-only",
            },
        );
        assert_eq!(shadows_only.mip_levels, 1);
        assert_eq!(shadows_only.placements.len(), 2);
    }

    #[test]
    fn preserve_hd_headroom_combines_cleanly_with_two_band_layout() {
        // 35 mipped bodies (40x30) + 33 small non-mipped shadows (8x8):
        // At max_texture_dim=512 (hd_limit=256):
        // - align=32 (6 levels) overflows 256 (4/row -> 9 rows = 288 > 256).
        // - align=16 (5 levels) with two-band packing fits 35 bodies in 7 rows
        //   (5/row -> 224 px) plus 33 shadows in 2 tight rows (17 px -> 241,
        //   rounded to 256 <= 256), preserving both 5 mip levels and 2x HD twin!
        let mut sizes = vec![[40u32, 30u32]; 35];
        let mut needs_mips = vec![true; 35];
        for _ in 0..33 {
            sizes.push([8, 8]);
            needs_mips.push(false);
        }
        let stepped = plan_atlas_layout(
            &sizes,
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 512,
                preserve_hd_headroom: true,
                needs_mips: Some(&needs_mips),
                log_label: "test-hd-two-band-step",
            },
        );
        assert_eq!(stepped.mip_levels, 5);
        assert!(stepped.width * 2 <= 512 && stepped.height * 2 <= 512);
        assert_eq!(stepped.placements.len(), sizes.len());

        // Single 64x32 body + 4x4 shadow at max_dim=128 (hd_limit=64):
        // align>=2 cannot fit 64+1=65 inside hd_limit=64, but single-level fits
        // in 64x37 <= 64, preserving 2x HD twin headroom.
        let single_hd = plan_atlas_layout(
            &[[64, 32], [4, 4]],
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 128,
                preserve_hd_headroom: true,
                needs_mips: Some(&[true, false]),
                log_label: "test-hd-two-band-single",
            },
        );
        assert_eq!(single_hd.mip_levels, 1);
        assert!(single_hd.width * 2 <= 128 && single_hd.height * 2 <= 128);
        assert_eq!(single_hd.placements.len(), 2);

        // 100x32 body + 8x8 shadow at max_dim=128 (hd_limit=64): even 1-level
        // exceeds hd_limit, so fall through to full max_dim with two-band mips.
        let fallthrough = plan_atlas_layout(
            &[[100, 32], [8, 8]],
            AtlasLayoutOptions {
                padding: 1,
                max_mip_levels: MAX_MIP_LEVELS,
                max_texture_dim: 128,
                preserve_hd_headroom: true,
                needs_mips: Some(&[true, false]),
                log_label: "test-hd-two-band-fallthrough",
            },
        );
        assert!(fallthrough.mip_levels > 1);
        assert!(fallthrough.width <= 128 && fallthrough.height <= 128);
        assert_eq!(fallthrough.placements.len(), 2);
    }

    #[test]
    fn lanczos2_handles_odd_dimensions_partial_alpha_and_undersized_slot_safely() {
        let srgb = SrgbTables::new();
        let mut scratch = SlotMipScratch::default();

        // 1. Mixed alpha coverage (alpha=255 white next to alpha=51 black) falls
        // back to exact alpha-weighted linear mean: (1.0*1.0 + 0.2*0.0) / 1.2 = 5/6.
        let mut alpha_rgba = vec![0u8; 4 * 4 * 4];
        alpha_rgba[0..4].copy_from_slice(&[255, 255, 255, 255]);
        alpha_rgba[4..8].copy_from_slice(&[0, 0, 0, 51]);
        let (mut mips_a, ranges_a) = allocate_mip_chain(32, 32, MAX_MIP_LEVELS);
        scratch.build_slot_mips(
            SlotMipSource {
                width: 4,
                height: 4,
                rgba: &alpha_rgba,
                mip_mask: &[],
            },
            SlotMipTarget {
                atlas_size: [32, 32],
                origin: [0, 0],
                slot_size: [32, 32],
                mip_levels: MAX_MIP_LEVELS,
            },
            &srgb,
            &mut mips_a,
            &ranges_a,
        );
        let expected_weighted = linear_to_srgb_u8(255.0 / (255.0 + 51.0));
        let got_l1 = mip_level_slice(&mips_a, 32, 32, 1)[0];
        assert!(
            got_l1.abs_diff(expected_weighted) <= 1,
            "expected alpha-weighted mean ~{expected_weighted}, got {got_l1}"
        );

        // 2. Odd-dimension solid sprite (33x17 in 64x32 slot) stays exact across
        // all 5 downsampled mip levels with zero edge drift or bleed.
        let odd_rgb = [135u8, 170, 95];
        let odd_rgba = [odd_rgb[0], odd_rgb[1], odd_rgb[2], 255].repeat(33 * 17);
        let (mut mips_odd, ranges_odd) = allocate_mip_chain(64, 32, MAX_MIP_LEVELS);
        scratch.build_slot_mips(
            SlotMipSource {
                width: 33,
                height: 17,
                rgba: &odd_rgba,
                mip_mask: &[],
            },
            SlotMipTarget {
                atlas_size: [64, 32],
                origin: [0, 0],
                slot_size: [64, 32],
                mip_levels: MAX_MIP_LEVELS,
            },
            &srgb,
            &mut mips_odd,
            &ranges_odd,
        );
        for level in 1..MAX_MIP_LEVELS {
            for px in mip_level_slice(&mips_odd, 64, 32, level).as_chunks::<4>().0 {
                assert_eq!(px, &[odd_rgb[0], odd_rgb[1], odd_rgb[2], 255]);
            }
        }

        // 3. Reusing populated `SlotMipScratch` with a slot smaller than
        // `1 << (mip_levels - 1)` skips zero-sized deeper levels without panicking.
        let tiny_rgba = [90u8, 120, 150, 255].repeat(4 * 4);
        let (mut mips_tiny, ranges_tiny) = allocate_mip_chain(4, 4, MAX_MIP_LEVELS);
        scratch.build_slot_mips(
            SlotMipSource {
                width: 4,
                height: 4,
                rgba: &tiny_rgba,
                mip_mask: &[],
            },
            SlotMipTarget {
                atlas_size: [4, 4],
                origin: [0, 0],
                slot_size: [4, 4],
                mip_levels: MAX_MIP_LEVELS,
            },
            &srgb,
            &mut mips_tiny,
            &ranges_tiny,
        );
    }
}
