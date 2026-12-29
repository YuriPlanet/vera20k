//! Synthesizes the 6-tab single-row sidebar buttons (`[6][5]`: 6 tabs × 5 SHP
//! button states) and matching 6-division `side1.shp` panel directly from each
//! side's loaded `tab00..03.shp` and `side1.shp` art.
//!
//! Algorithm:
//! 1. Reconstruct 6 individual 3D blank button capsules via 9-slice horizontal
//!    resampling aligned vertically to the bay's smooth arch envelope, preserving
//!    each button's rounded corners, specular bevels, outer dome/arch contour,
//!    and native 1px chrome housing gap (when `pitch > tab_w`).
//! 2. Learn exact per-state plate transforms (`f2 -> f1/f3/f4`) from non-icon
//!    interior pixels with chromaticity gating so neutral metallic bezels never
//!    pick up active-glass tint and silver plates stay unaltered when stock art
//!    only recolors the icon.
//! 3. Extract the real artist-drawn icons from `tab00..03.shp` for the first 4
//!    tabs (Building, Defense, Infantry, Vehicles) and fit them with a unified
//!    optical scale using premultiplied Lanczos-2 resampling so narrow icons
//!    (Infantry) match their peers' height without clipping.
//! 4. Sample each side's real 3D icon lighting/material from `tab01` (solid
//!    shield interior) and render the two new icons (Aircraft, Naval Anchor)
//!    through a 4×4 supersampled SDF shader matching debossed glass, raised 3D
//!    enamel/jewel, flat-bevel emblem, or hollow glowing wireframe styles.
//! 5. Rebuild `side1.shp` by healing the 3 original 4-tab divider notches,
//!    projecting the sampled native upper-rim divider modulation onto the 5 new
//!    6-tab boundaries, and compositing the 6 blank button sockets into the bay.

use std::f32::consts::PI;

use super::{RenderedChromeEntry, SidebarChromeEntry, SidebarTheme};
use crate::ui::sidebar::six_tab_spans;

/// Six-tab button sprite matrix: `[tab_index (0..6)][frame (0..5)]`.
/// Frame convention matches `ShapeButtonClass::Draw`:
/// 0 = idle, 1 = active/selected, 2 = disabled (blank), 3 = flash-off, 4 = flash-on.
pub(crate) type SixTabArt = [[Option<SidebarChromeEntry>; 5]; 6];

/// Per-channel affine plate transform learned from non-icon plate pixels.
#[derive(Clone, Copy)]
struct PlateTransform {
    enabled: bool,
    gain: [f32; 3],
    bias: [f32; 3],
    /// When true, restrict the transform to blue glass pixels (`B - R > 18`)
    /// so neutral silver/chrome bezel corners stay untinted.
    blue_glass_only: bool,
}

impl PlateTransform {
    const IDENTITY: Self = Self {
        enabled: false,
        gain: [1.0, 1.0, 1.0],
        bias: [0.0, 0.0, 0.0],
        blue_glass_only: false,
    };
}

/// 3D material profile sampled directly from a side's native `tab01` icon.
#[derive(Clone, Copy)]
struct IconMaterial {
    hi: [f32; 3],
    mid: [f32; 3],
    lo: [f32; 3],
    debossed: bool,
    hologram: bool,
    warm_gold_bevel: bool,
    tl_white_rim: bool,
    tl_dark_br_white: bool,
    br_plate_bright: bool,
    br_rim: [f32; 3],
}

/// Extracted artist icon bitmap plus its core (unpadded) visual dimensions
/// and core center coordinates for sub-pixel optical alignment.
struct ExtractedIcon {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    core_w: u32,
    core_h: u32,
    /// Horizontal center of the core emblem inside `[0..width]` edge coordinates.
    core_cx: f32,
    /// Vertical center of the core emblem inside `[0..height]` edge coordinates.
    core_cy: f32,
    /// Original artist's vertical core center in `0..tab_h` pixel-index coords.
    native_cy: f32,
}

#[derive(Clone, Copy)]
enum SdfIcon {
    Building,
    Defense,
    Infantry,
    Vehicle,
    Aircraft,
    Anchor,
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn rgb_luma(r: f32, g: f32, b: f32) -> f32 {
    r * 0.299 + g * 0.587 + b * 0.114
}

fn rgb_sat(r: f32, g: f32, b: f32) -> f32 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn pixel_at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let off = ((y * w + x) * 4) as usize;
    if off + 4 <= rgba.len() {
        [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]]
    } else {
        [0, 0, 0, 0]
    }
}

fn entry_pixel(entry: &RenderedChromeEntry, x: u32, y: u32) -> [u8; 4] {
    pixel_at(&entry.rgba, entry.width, x, y)
}

fn has_valid_rgba(entry: &RenderedChromeEntry) -> bool {
    entry
        .width
        .checked_mul(entry.height)
        .and_then(|pixels| (pixels as usize).checked_mul(4))
        .is_some_and(|bytes| entry.rgba.len() >= bytes)
}

fn luma_u8(p: [u8; 4]) -> f32 {
    if p[3] < 128 {
        0.0
    } else {
        rgb_luma(f32::from(p[0]), f32::from(p[1]), f32::from(p[2]))
    }
}

fn l1_rgb(a: [u8; 4], b: [u8; 4]) -> f32 {
    (f32::from(a[0]) - f32::from(b[0])).abs()
        + (f32::from(a[1]) - f32::from(b[1])).abs()
        + (f32::from(a[2]) - f32::from(b[2])).abs()
}

fn median_f32(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(f32::total_cmp);
    let mid = vals.len() / 2;
    if vals.len().is_multiple_of(2) {
        0.5 * (vals[mid - 1] + vals[mid])
    } else {
        vals[mid]
    }
}

fn percentile_f32(vals: &[f32], pct: f32) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(f32::total_cmp);
    let idx = (((sorted.len() - 1) as f32) * pct.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn interp_piecewise(x: f32, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
    if (x1 - x0).abs() < 1e-6 {
        return y0;
    }
    let t = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
    lerp_f32(y0, y1, t)
}

// ============================================================================
// 1. 3D Individual Button Capsule & Arch-Aligned Plate Synthesis
// ============================================================================

/// Count consecutive dark edge columns (`mean_luma < 75` across the middle rows)
/// starting from the left (`from_right = false`) or right (`from_right = true`).
fn edge_dark_cols(entry: &RenderedChromeEntry, from_right: bool) -> u32 {
    let w = entry.width;
    let h = entry.height;
    if w < 6 || h < 8 {
        return 0;
    }
    let y0 = (h / 5).max(2);
    let y1 = h.saturating_sub(y0).max(y0 + 1);
    let rows = (y1 - y0) as f32;
    let mut count = 0u32;
    for step in 0..6.min(w / 2) {
        let x = if from_right { w - 1 - step } else { step };
        let mean_l: f32 = (y0..y1).map(|y| luma_u8(entry_pixel(entry, x, y))).sum::<f32>() / rows;
        if mean_l < 75.0 {
            count += 1;
        } else {
            break;
        }
    }
    count
}

/// Stitch the 4 native blank tab frames at native pitch and smoothly heal the
/// 3 old 4-tab divider seams to recover the continuous outer arch envelope
/// while preserving crisp 1:1 native surface texture between seams.
fn stitch_and_heal_bay(blanks: [&RenderedChromeEntry; 4], pitch: u32) -> (Vec<u8>, u32, u32) {
    let tab_w = blanks[0].width.max(1);
    let bay_h = blanks.iter().map(|b| b.height).max().unwrap_or(28).max(1);
    let bay_w = pitch * 3 + tab_w;
    let mut rgba = vec![0u8; (bay_w * bay_h * 4) as usize];

    for (i, blank) in blanks.iter().enumerate() {
        let ox = (i as u32) * pitch;
        for y in 0..blank.height.min(bay_h) {
            for x in 0..blank.width {
                let dst_x = ox + x;
                if dst_x >= bay_w {
                    continue;
                }
                let p = entry_pixel(blank, x, y);
                if p[3] >= 128 {
                    let off = ((y * bay_w + dst_x) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&p);
                }
            }
        }
    }

    let has_gap = pitch > tab_w;
    let mid_y0 = (bay_h / 4).max(2);
    let mid_y1 = bay_h.saturating_sub(mid_y0).max(mid_y0 + 1);

    for seam_idx in 1..=3u32 {
        let sx = seam_idx * pitch;
        if sx >= bay_w {
            continue;
        }
        // Check if this seam is a tight, sharp vertical dark grid line (e.g.
        // 1-2px black line with bright flanks immediately beside it): heal only
        // the tight dark columns so surrounding weathered grain stays 1:1 sharp.
        let mut tight_dark: Option<(u32, u32)> = None;
        if !has_gap {
            let scan_lo = sx.saturating_sub(3);
            let scan_hi = (sx + 2).min(bay_w.saturating_sub(1));
            let mut dark_lo = None;
            let mut dark_hi = None;
            for x in scan_lo..=scan_hi {
                let ml: f32 = (mid_y0..mid_y1)
                    .map(|y| luma_u8(pixel_at(&rgba, bay_w, x, y)))
                    .sum::<f32>()
                    / (mid_y1 - mid_y0) as f32;
                if ml < 42.0 {
                    dark_lo.get_or_insert(x);
                    dark_hi = Some(x);
                }
            }
            if let (Some(d0), Some(d1)) = (dark_lo, dark_hi)
                && d1.saturating_sub(d0) <= 2
                && d0 > 0
                && d1 + 1 < bay_w
            {
                let fl_l: f32 = (mid_y0..mid_y1)
                    .map(|y| luma_u8(pixel_at(&rgba, bay_w, d0 - 1, y)))
                    .sum::<f32>()
                    / (mid_y1 - mid_y0) as f32;
                let fl_r: f32 = (mid_y0..mid_y1)
                    .map(|y| luma_u8(pixel_at(&rgba, bay_w, d1 + 1, y)))
                    .sum::<f32>()
                    / (mid_y1 - mid_y0) as f32;
                if fl_l >= 75.0 && fl_r >= 75.0 {
                    tight_dark = Some((d0 - 1, d1 + 1));
                }
            }
        }

        if let Some((lx, rx)) = tight_dark {
            let span = (rx - lx) as f32;
            for y in 0..bay_h {
                let pl = pixel_at(&rgba, bay_w, lx, y);
                let pr = pixel_at(&rgba, bay_w, rx, y);
                if pl[3] < 64 && pr[3] < 64 {
                    continue;
                }
                for x in (lx + 1)..rx {
                    let t = (x - lx) as f32 / span;
                    let off = ((y * bay_w + x) * 4) as usize;
                    for c in 0..4 {
                        rgba[off + c] =
                            clamp_u8(lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t));
                    }
                }
            }
            continue;
        }

        let heal_half: u32 = if has_gap { 5 } else { 3 };
        for y in 0..bay_h {
            // Follow slightly slanted seams per-row by centering on the local
            // luma minimum near `sx` on zero-gap arched bays.
            let center_x = if has_gap {
                sx
            } else {
                let s0 = sx.saturating_sub(4);
                let s1 = (sx + 3).min(bay_w.saturating_sub(1));
                let mut best_x = sx;
                let mut best_l = f32::INFINITY;
                for x in s0..=s1 {
                    let p = pixel_at(&rgba, bay_w, x, y);
                    if p[3] >= 128 {
                        let l = luma_u8(p);
                        if l < best_l {
                            best_l = l;
                            best_x = x;
                        }
                    }
                }
                best_x
            };
            let lx = center_x.saturating_sub(heal_half);
            let rx = (center_x + heal_half).min(bay_w.saturating_sub(1));
            if rx <= lx + 1 {
                continue;
            }
            let pl = pixel_at(&rgba, bay_w, lx, y);
            let pr = pixel_at(&rgba, bay_w, rx, y);
            if pl[3] < 64 && pr[3] < 64 {
                continue;
            }
            let span = (rx - lx) as f32;
            for x in (lx + 1)..rx {
                let t = (x - lx) as f32 / span;
                let off = ((y * bay_w + x) * 4) as usize;
                for c in 0..4 {
                    rgba[off + c] = clamp_u8(lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t));
                }
            }
        }
    }

    (rgba, bay_w, bay_h)
}

/// Detect the per-column `(top_y, bot_y)` vertical span of the button face.
fn detect_arch_band(rgba: &[u8], w: u32, h: u32) -> (Vec<f32>, Vec<f32>) {
    let mut top = vec![0.0f32; w as usize];
    let mut bot = vec![(h.saturating_sub(1)) as f32; w as usize];
    for x in 0..w {
        let mut max_l = 0.0f32;
        let mut any_opaque = false;
        let mut first_opaque = 0u32;
        for y in 0..h {
            let p = pixel_at(rgba, w, x, y);
            if p[3] >= 128 {
                if !any_opaque {
                    first_opaque = y;
                    any_opaque = true;
                }
                let l = luma_u8(p);
                if l > max_l {
                    max_l = l;
                }
            }
        }
        if !any_opaque {
            continue;
        }
        let thr_top = (max_l * 0.48).max(42.0);
        let mut found_top = first_opaque;
        for y in 0..h {
            let p = pixel_at(rgba, w, x, y);
            if p[3] >= 128 && luma_u8(p) >= thr_top {
                found_top = y;
                break;
            }
        }
        top[x as usize] = found_top as f32;

        let start_y = (found_top + 6).min(h.saturating_sub(1));
        // Scan upward from the bottom edge using a relative-capped threshold
        // so isolated slightly-lighter pixels (e.g. luma 32 vs 20 on Allied
        // `tab02` row 26) on the dark bottom rim never cause 1px vertical dents.
        let thr_bot = (max_l * 0.30).clamp(28.0, 36.0);
        let mut found_bot = start_y;
        for y in (start_y..h).rev() {
            let p = pixel_at(rgba, w, x, y);
            if p[3] >= 128 && luma_u8(p) >= thr_bot {
                found_bot = y;
                break;
            }
        }
        bot[x as usize] = found_bot as f32;
    }
    (top, bot)
}

fn smooth_curve(vals: &[f32], med_r: usize, avg_r: usize) -> Vec<f32> {
    let n = vals.len();
    if n == 0 {
        return Vec::new();
    }
    let mut med = vec![0.0f32; n];
    let mut scratch = Vec::with_capacity(med_r * 2 + 1);
    for (i, dst) in med.iter_mut().enumerate() {
        scratch.clear();
        let lo = i.saturating_sub(med_r);
        let hi = (i + med_r + 1).min(n);
        scratch.extend_from_slice(&vals[lo..hi]);
        *dst = median_f32(&mut scratch);
    }
    let mut out = vec![0.0f32; n];
    for (i, dst) in out.iter_mut().enumerate() {
        let lo = i.saturating_sub(avg_r);
        let hi = (i + avg_r + 1).min(n);
        let sum: f32 = med[lo..hi].iter().sum();
        *dst = sum / (hi - lo) as f32;
    }
    out
}

/// True when all 4 native tabs share a flat horizontal top across their middle
/// band (e.g. cylindrical rollers), false for curved domes or arched panels.
fn is_globally_flat_bay(blanks: [&RenderedChromeEntry; 4]) -> bool {
    let w = blanks[0].width as usize;
    if w < 8 {
        return true;
    }
    let q1 = w / 4;
    let mid = w / 2;
    let q3 = (3 * w) / 4;
    let mut min_med = f32::INFINITY;
    let mut max_med = f32::NEG_INFINITY;
    let mut max_slope = 0.0f32;
    for b in blanks {
        let (top, _) = detect_arch_band(&b.rgba, b.width, b.height);
        if top.len() < q3 || q3 <= mid || mid <= q1 {
            return true;
        }
        let mut all_mid = top[q1..q3].to_vec();
        let m = median_f32(&mut all_mid);
        min_med = min_med.min(m);
        max_med = max_med.max(m);

        let mut left = top[q1..mid].to_vec();
        let mut right = top[mid..q3].to_vec();
        let slope = (median_f32(&mut left) - median_f32(&mut right)).abs();
        max_slope = max_slope.max(slope);
    }
    (max_med - min_med) <= 0.8 && max_slope <= 0.5
}

fn sample_col_aligned(
    src_rgba: &[u8],
    sw: u32,
    sh: u32,
    src_u: f32,
    src_top: f32,
    src_bot: f32,
    dst_top: f32,
    dst_bot: f32,
    bay_h: u32,
    force_flat: bool,
) -> Vec<[f32; 4]> {
    let u_clamped = src_u.clamp(0.0, sw.saturating_sub(1) as f32);
    let u0 = u_clamped.floor() as u32;
    let u1 = (u0 + 1).min(sw.saturating_sub(1));
    let fu = u_clamped - u0 as f32;

    let sample_h = |y: u32| -> [f32; 4] {
        let p0 = pixel_at(src_rgba, sw, u0, y);
        let p1 = pixel_at(src_rgba, sw, u1, y);
        [
            lerp_f32(f32::from(p0[0]), f32::from(p1[0]), fu),
            lerp_f32(f32::from(p0[1]), f32::from(p1[1]), fu),
            lerp_f32(f32::from(p0[2]), f32::from(p1[2]), fu),
            lerp_f32(f32::from(p0[3]), f32::from(p1[3]), fu),
        ]
    };

    let mut col = vec![[0.0f32; 4]; bay_h as usize];
    if force_flat || ((dst_top - src_top).abs() < 0.55 && (dst_bot - src_bot).abs() < 0.55) {
        for y in 0..bay_h {
            col[y as usize] = sample_h(y.min(sh.saturating_sub(1)));
        }
        return col;
    }

    let dst_span = (dst_bot - dst_top).max(4.0);
    let src_span = (src_bot - src_top).max(4.0);
    let ratio = src_span / dst_span;
    let pure_shift = !(0.80..=1.25).contains(&ratio);
    let shift = src_top - dst_top;
    let max_sy = sh.saturating_sub(1) as f32;

    for y in 0..bay_h {
        let yf = y as f32;
        let sy = if pure_shift {
            yf + shift
        } else if yf < dst_top {
            src_top - (dst_top - yf)
        } else if yf > dst_bot {
            src_bot + (yf - dst_bot)
        } else {
            src_top + ((yf - dst_top) / dst_span) * src_span
        };
        let sy = sy.clamp(0.0, max_sy);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh.saturating_sub(1));
        let fy = sy - y0 as f32;
        let p0 = sample_h(y0);
        let p1 = sample_h(y1);
        col[y as usize] = [
            lerp_f32(p0[0], p1[0], fy),
            lerp_f32(p0[1], p1[1], fy),
            lerp_f32(p0[2], p1[2], fy),
            lerp_f32(p0[3], p1[3], fy),
        ];
    }
    col
}

struct BlankBaySynthesis {
    plates: [Vec<u8>; 6],
    spans: [(u32, u32); 6],
    bay_h: u32,
    env_top: Vec<f32>,
    env_bot: Vec<f32>,
    flat_bay: bool,
    has_gap: bool,
}

/// Synthesize 6 blank plates directly from the 1:1 healed continuous bay
/// (preserving native grain and seamless upper-rim continuity) and stamp the
/// crisp vertical center-seam profile (`blanks[1]` right + `blanks[2]` left)
/// at all 5 internal boundaries.
fn build_continuous_band_plates(
    blanks: [&RenderedChromeEntry; 4],
    healed_bay: &[u8],
    bay_w: u32,
    bay_h: u32,
    spans: [(u32, u32); 6],
    env_top: &[f32],
    env_bot: &[f32],
    t_tops: &[Vec<f32>; 4],
    t_bots: &[Vec<f32>; 4],
    flat_bay: bool,
) -> [Vec<u8>; 6] {
    let mut plates: [Vec<u8>; 6] = std::array::from_fn(|idx| {
        let (x0, span_w) = spans[idx];
        let mut plate = vec![0u8; (span_w * bay_h * 4) as usize];
        for y in 0..bay_h {
            for x in 0..span_w {
                let gx = (x0 + x).min(bay_w.saturating_sub(1));
                let p = pixel_at(healed_bay, bay_w, gx, y);
                let off = ((y * span_w + x) * 4) as usize;
                plate[off..off + 4].copy_from_slice(&p);
            }
        }
        plate
    });

    // Learn the center-seam vertical profile from `b1` right 3 cols (`k = -3..0`)
    // and `b2` left 3 cols (`k = 0..3`) relative to their immediate interior refs.
    let b1 = blanks[1];
    let b2 = blanks[2];
    if b1.width < 8 || b2.width < 8 {
        return plates;
    }
    let ref_r_x = b1.width - 4;
    let ref_l_x = 3u32;
    let c_top = 0.5
        * (t_tops[1].get(ref_r_x as usize).copied().unwrap_or(0.0)
            + t_tops[2].get(ref_l_x as usize).copied().unwrap_or(0.0));
    let c_bot = 0.5
        * (t_bots[1]
            .get(ref_r_x as usize)
            .copied()
            .unwrap_or(bay_h.saturating_sub(1) as f32)
            + t_bots[2]
                .get(ref_l_x as usize)
                .copied()
                .unwrap_or(bay_h.saturating_sub(1) as f32));
    let c_span = (c_bot - c_top).max(4.0);

    // Per-column (`k in -3..=2`, index `ki = (k + 3) as usize`), per-row RGB ratio
    // and whether this column actually belongs to the divider seam.
    let mut ratios = vec![vec![[1.0f32; 3]; bay_h as usize]; 6];
    let mut active = [false; 6];
    let face_y0 = (c_top.round() as u32).min(bay_h.saturating_sub(1));
    let face_y1 = (c_bot.round() as u32).min(bay_h.saturating_sub(1));
    for ki in 0..6usize {
        let k = ki as i32 - 3;
        let (entry, sx, rx) = if k < 0 {
            (b1, (b1.width as i32 + k) as u32, ref_r_x)
        } else {
            (b2, k as u32, ref_l_x)
        };
        let mut devs = Vec::new();
        for y in 0..bay_h {
            let ey = y.min(entry.height.saturating_sub(1));
            let ps = entry_pixel(entry, sx, ey);
            let pr = entry_pixel(entry, rx, ey);
            if ps[3] < 128 || pr[3] < 128 {
                continue;
            }
            let ls = luma_u8(ps);
            let lr = luma_u8(pr);
            if lr > 20.0 {
                if ls < 12.0 && lr >= 55.0 {
                    ratios[ki][y as usize] = [0.0, 0.0, 0.0];
                } else {
                    for c in 0..3 {
                        let base = f32::from(pr[c]);
                        ratios[ki][y as usize][c] = if base > 12.0 {
                            (f32::from(ps[c]) / base).clamp(0.0, 1.45)
                        } else {
                            1.0
                        };
                    }
                }
                if y >= face_y0 && y <= face_y1 {
                    devs.push((ls / lr - 1.0).abs());
                }
            }
        }
        if devs.len() >= 4 && median_f32(&mut devs) > 0.14 {
            active[ki] = true;
            // On flat-top dark-grid bays (e.g. stone walls whose center valley
            // dips down onto row 0), avoid carrying a soft anti-aliased notch
            // from row 0 of the center seam onto every straight vertical divider.
            if flat_bay && bay_h >= 4 {
                let r1_max = ratios[ki][1][0].max(ratios[ki][1][1]).max(ratios[ki][1][2]);
                let r0_max = ratios[ki][0][0].max(ratios[ki][0][1]).max(ratios[ki][0][2]);
                if r1_max < 0.05 && r0_max < 0.35 {
                    ratios[ki][0] = ratios[ki][1];
                }
            }
        }
    }

    if !active.iter().any(|&a| a) {
        return plates;
    }

    // Stamp active seam columns onto all 5 internal boundaries, vertically
    // aligned to the local arch envelope when `!flat_bay`.
    for bnd in 0..5usize {
        let (x0_l, w_l) = spans[bnd];
        let (x0_r, w_r) = spans[bnd + 1];
        for ki in 0..6usize {
            if !active[ki] {
                continue;
            }
            let k = ki as i32 - 3;
            let (plate_idx, local_x, gx) = if k < 0 {
                let lx_i = w_l as i32 + k;
                if lx_i < 0 {
                    continue;
                }
                let lx = lx_i as u32;
                (bnd, lx, (x0_l + lx).min(bay_w.saturating_sub(1)))
            } else {
                let lx = k as u32;
                if lx >= w_r {
                    continue;
                }
                (bnd + 1, lx, (x0_r + lx).min(bay_w.saturating_sub(1)))
            };
            let span_w = spans[plate_idx].1;
            let dst_top = env_top[gx as usize];
            let dst_bot = env_bot[gx as usize];
            let dst_span = (dst_bot - dst_top).max(4.0);
            let plate = &mut plates[plate_idx];
            for y in 0..bay_h {
                let yf = y as f32;
                let src_y = if flat_bay {
                    y
                } else {
                    // Stay strictly inside the curved button face so we never
                    // darken the top trough or bottom metallic frame.
                    if yf < dst_top - 0.5 || yf > dst_bot + 0.5 {
                        continue;
                    }
                    let t = ((yf - dst_top) / dst_span).clamp(0.0, 1.0);
                    (c_top + t * c_span)
                        .round()
                        .clamp(0.0, bay_h.saturating_sub(1) as f32) as u32
                };
                let off = ((y * span_w + local_x) * 4) as usize;
                if plate[off + 3] < 128 {
                    continue;
                }
                let r = ratios[ki][src_y as usize];
                for c in 0..3 {
                    plate[off + c] = clamp_u8(f32::from(plate[off + c]) * r[c]);
                }
            }
        }
    }

    plates
}

/// Synthesize 6 individual sculpted roller plates when `!has_gap` and every
/// native tab has dark-shaded sidewalls on both sides (e.g. cylindrical rollers
/// with a wide central divider bar). Keeps outer frames on Tabs 0 & 5, clean
/// symmetric narrow seams on `0|1`, `1|2`, `3|4`, `4|5`, and a slimmed center
/// rib aligned to Repair/Sell at `2|3`.
fn build_symmetric_roller_plates(
    blanks: [&RenderedChromeEntry; 4],
    spans: [(u32, u32); 6],
    bay_h: u32,
) -> [Vec<u8>; 6] {
    let dw = blanks[0].width.max(1);
    let dh = blanks[0].height.max(1);
    let narrow_l_src = blanks[3]; // clean 1-2px narrow dark left edge
    let narrow_r_src = blanks[0]; // clean 1-2px narrow dark right edge
    let center_l_src = blanks[1]; // right edge holds the center divider rib
    let center_r_src = blanks[2]; // left edge holds the center divider rib

    // Measure the clean roller body span inside `b1` (between its narrow left
    // seam and its wide center-bar right edge) and `b2` (mirror).
    let b1_dark_l = edge_dark_cols(blanks[1], false).min(dw / 4);
    let b1_dark_r = edge_dark_cols(blanks[1], true).min(dw / 3);
    let b2_dark_l = edge_dark_cols(blanks[2], false).min(dw / 3);
    let b2_dark_r = edge_dark_cols(blanks[2], true).min(dw / 4);

    let outer_edge = 4.min(dw / 4).max(1);
    let inner_edge = 2u32;

    std::array::from_fn(|idx| {
        let (_, span_w) = spans[idx];
        let mut plate = vec![0u8; (span_w * bay_h * 4) as usize];
        let left_w = if idx == 0 { outer_edge } else { inner_edge }.min(span_w / 3);
        let right_w = if idx == 5 { outer_edge } else { inner_edge }.min(span_w / 3);
        let body_w = span_w.saturating_sub(left_w + right_w).max(1);

        // Pick a symmetric roller body donor (strip the wide center bar so every
        // roller highlight stays dead-center behind its icon).
        let (body_src, src_x0, src_x1) = match idx {
            0 => (blanks[0], outer_edge, dw.saturating_sub(inner_edge)),
            5 => (blanks[3], inner_edge, dw.saturating_sub(outer_edge)),
            1 | 2 => (
                blanks[1],
                b1_dark_l.max(inner_edge),
                dw.saturating_sub(b1_dark_r.max(inner_edge)),
            ),
            _ => (
                blanks[2],
                b2_dark_l.max(inner_edge),
                dw.saturating_sub(b2_dark_r.max(inner_edge)),
            ),
        };
        let src_span = src_x1.saturating_sub(src_x0).max(1) as f32;

        for x in 0..span_w {
            for y in 0..bay_h {
                let sy = y.min(dh.saturating_sub(1));
                let px: [u8; 4] = if x < left_w {
                    if idx == 0 {
                        entry_pixel(blanks[0], x.min(dw - 1), sy)
                    } else if idx == 3 {
                        // Slimmed center rib on left of Tab 3 (aligned at x = 84).
                        entry_pixel(center_r_src, x.min(dw - 1), sy)
                    } else {
                        entry_pixel(narrow_l_src, x.min(dw - 1), sy)
                    }
                } else if x >= span_w.saturating_sub(right_w) {
                    let from_end = span_w - x;
                    let sx = dw.saturating_sub(from_end).min(dw - 1);
                    if idx == 5 {
                        entry_pixel(blanks[3], sx, sy)
                    } else if idx == 2 {
                        // Slimmed center rib on right of Tab 2 (aligned at x = 84).
                        entry_pixel(center_l_src, sx, sy)
                    } else {
                        entry_pixel(narrow_r_src, sx, sy)
                    }
                } else {
                    let u = src_x0 as f32 + ((x - left_w) as f32 + 0.5) / body_w as f32 * src_span
                        - 0.5;
                    let u_clamped = u.clamp(0.0, (dw - 1) as f32);
                    let u0 = u_clamped.floor() as u32;
                    let u1 = (u0 + 1).min(dw - 1);
                    let fu = u_clamped - u0 as f32;
                    let p0 = entry_pixel(body_src, u0, sy);
                    let p1 = entry_pixel(body_src, u1, sy);
                    [
                        clamp_u8(lerp_f32(f32::from(p0[0]), f32::from(p1[0]), fu)),
                        clamp_u8(lerp_f32(f32::from(p0[1]), f32::from(p1[1]), fu)),
                        clamp_u8(lerp_f32(f32::from(p0[2]), f32::from(p1[2]), fu)),
                        clamp_u8(lerp_f32(f32::from(p0[3]), f32::from(p1[3]), fu)),
                    ]
                };
                let off = ((y * span_w + x) * 4) as usize;
                plate[off..off + 4].copy_from_slice(&px);
            }
        }
        plate
    })
}

fn build_six_blank_plates(
    blanks: [&RenderedChromeEntry; 4],
    pitch: u32,
    side1: Option<(&RenderedChromeEntry, u32, u32)>,
) -> BlankBaySynthesis {
    let tab_w = blanks[0].width.max(1);
    let (healed_bay, bay_w, bay_h) = stitch_and_heal_bay(blanks, pitch);
    let spans = six_tab_spans(bay_w);
    let has_gap = pitch > tab_w;
    let flat_bay = is_globally_flat_bay(blanks);

    let (raw_top, raw_bot) = detect_arch_band(&healed_bay, bay_w, bay_h);
    let env_top = smooth_curve(&raw_top, 3, 2);
    let env_bot = smooth_curve(&raw_bot, 3, 2);

    let mut t_tops: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::new());
    let mut t_bots: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::new());
    for i in 0..4 {
        let (tt, tb) = detect_arch_band(&blanks[i].rgba, blanks[i].width, blanks[i].height);
        t_tops[i] = smooth_curve(&tt, 2, 1);
        t_bots[i] = smooth_curve(&tb, 2, 1);
    }

    // Zero-gap sidebars split cleanly into two geometric styles:
    // - Individual dark-bordered rollers (both left & right of inner tabs have
    //   wide dark sidewalls on a flat bay, e.g. cylindrical metallic rollers).
    // - Continuous arched / slab bands (stone walls or curved steel arches
    //   divided by thin seams): keep 1:1 native surface pixels from `healed_bay`
    //   and stamp the crisp vertical center-seam profile onto all 5 boundaries.
    if !has_gap {
        let is_individual_rollers = flat_bay
            && edge_dark_cols(blanks[1], false) >= 2
            && edge_dark_cols(blanks[1], true) >= 2
            && edge_dark_cols(blanks[2], false) >= 2
            && edge_dark_cols(blanks[2], true) >= 2;
        if is_individual_rollers {
            let center_dark = edge_dark_cols(blanks[1], true) + edge_dark_cols(blanks[2], false);
            let outer_dark = edge_dark_cols(blanks[0], true) + edge_dark_cols(blanks[1], false);
            if center_dark >= outer_dark + 2 {
                let plates = build_symmetric_roller_plates(blanks, spans, bay_h);
                return BlankBaySynthesis {
                    plates,
                    spans,
                    bay_h,
                    env_top,
                    env_bot,
                    flat_bay,
                    has_gap,
                };
            }
        } else {
            let plates = build_continuous_band_plates(
                blanks,
                &healed_bay,
                bay_w,
                bay_h,
                spans,
                &env_top,
                &env_bot,
                &t_tops,
                &t_bots,
                flat_bay,
            );
            return BlankBaySynthesis {
                plates,
                spans,
                bay_h,
                env_top,
                env_bot,
                flat_bay,
                has_gap,
            };
        }
    }

    // Extract native 1px chrome divider column from `side1` when `pitch > tab_w` (Allied).
    // Prefer the flat center gap (`tab_x + pitch + tab_w`) over the sloped first gap.
    let gap_col: Option<(Vec<u8>, f32, f32)> = if has_gap {
        side1.and_then(|(s1, tab_x, tab_y)| {
            let center_gx = tab_x + pitch + tab_w;
            let (gx, use_center) = if center_gx < s1.width {
                (center_gx, true)
            } else {
                (tab_x + tab_w, false)
            };
            if gx >= s1.width || tab_y + bay_h > s1.height {
                return None;
            }
            let mut col_rgba = vec![0u8; (bay_h * 4) as usize];
            for y in 0..bay_h {
                let p = entry_pixel(s1, gx, tab_y + y);
                let off = (y * 4) as usize;
                col_rgba[off..off + 4].copy_from_slice(&p);
            }
            let (li, ri) = if use_center { (1, 2) } else { (0, 1) };
            let gap_top = 0.5
                * (t_tops[li].last().copied().unwrap_or(0.0)
                    + t_tops[ri].first().copied().unwrap_or(0.0));
            let gap_bot = 0.5
                * (t_bots[li].last().copied().unwrap_or(bay_h as f32 - 1.0)
                    + t_bots[ri].first().copied().unwrap_or(bay_h as f32 - 1.0));
            Some((col_rgba, gap_top, gap_bot))
        })
    } else {
        None
    };

    let edge_px: u32 = 4.min(tab_w / 3).max(1);
    let outer_keep: u32 = (if has_gap { 6 } else { 7 }).min(tab_w.saturating_sub(edge_px));

    let plates = std::array::from_fn(|idx| {
        let (x0, span_w) = spans[idx];
        let mut plate = vec![0u8; (span_w * bay_h * 4) as usize];
        let btn_w = if has_gap && idx < 5 {
            span_w.saturating_sub(1).max(1)
        } else {
            span_w
        };

        let donor_idx = match idx {
            0 => 0,
            5 => 3,
            1 | 2 => 1,
            _ => 2,
        };
        let donor = blanks[donor_idx];
        let dw = donor.width.max(1);
        let dh = donor.height.max(1);
        let d_top = &t_tops[donor_idx];
        let d_bot = &t_bots[donor_idx];

        let outer_k = outer_keep.min(btn_w.saturating_sub(edge_px));
        // On gap-separated buttons (Allied blue glass), native Tab 1 carries 1px
        // dark shaded outer columns (`x = 0` and `x = dw - 1`) that narrow the
        // synthesized Tab 1 bright face to 16px (leaving 3px gaps on both sides
        // while Tabs 3..5 have 2px gaps). Trim those 1px dark outer borders on
        // `idx == 1` only so the full 18px button width becomes bright glass and
        // the 2px right bright bevel shifts cleanly to `x = 16..=17`.
        let (trim_l, trim_r) = if has_gap && idx == 1 && dw > 2 * edge_px + 2 {
            let y0 = (dh / 4).max(2);
            let y1 = (dh * 3 / 4).min(dh.saturating_sub(2));
            let col_med_luma = |cx: u32| -> f32 {
                let mut vals: Vec<f32> = (y0..=y1)
                    .map(|y| luma_u8(entry_pixel(donor, cx, y)))
                    .collect();
                if vals.is_empty() {
                    0.0
                } else {
                    median_f32(&mut vals)
                }
            };
            let q1 = dw / 4;
            let q3 = ((dw * 3) / 4).max(q1 + 1);
            let mut mid_vals: Vec<f32> = (q1..q3).map(col_med_luma).collect();
            let mid_luma = if mid_vals.is_empty() {
                0.0
            } else {
                median_f32(&mut mid_vals)
            };
            let dark_edge_thr = mid_luma * 0.65;
            (
                u32::from(mid_luma >= 40.0 && col_med_luma(0) < dark_edge_thr),
                u32::from(mid_luma >= 40.0 && col_med_luma(dw - 1) < dark_edge_thr),
            )
        } else {
            (0, 0)
        };
        let src_l = trim_l;
        let src_r = dw.saturating_sub(trim_r);
        let eff_dw = src_r.saturating_sub(src_l).max(1);
        let edge_l = edge_px.saturating_sub(trim_l).max(1);
        let edge_r = edge_px.saturating_sub(trim_r).max(1);

        for x in 0..btn_w {
            let gx = (x0 + x).min(bay_w.saturating_sub(1));
            let mut col = if idx == 0 && x < outer_k && x < dw {
                (0..bay_h)
                    .map(|y| {
                        let p = entry_pixel(donor, x, y.min(dh - 1));
                        [
                            f32::from(p[0]),
                            f32::from(p[1]),
                            f32::from(p[2]),
                            f32::from(p[3]),
                        ]
                    })
                    .collect::<Vec<_>>()
            } else if idx == 5 && x >= btn_w.saturating_sub(outer_k) {
                let src_x = dw.saturating_sub(btn_w - x).min(dw - 1);
                (0..bay_h)
                    .map(|y| {
                        let p = entry_pixel(donor, src_x, y.min(dh - 1));
                        [
                            f32::from(p[0]),
                            f32::from(p[1]),
                            f32::from(p[2]),
                            f32::from(p[3]),
                        ]
                    })
                    .collect::<Vec<_>>()
            } else {
                let u = if idx == 0 {
                    if x >= btn_w.saturating_sub(edge_px) {
                        dw.saturating_sub(btn_w - x) as f32
                    } else {
                        let mid_dst = btn_w.saturating_sub(outer_k + edge_px).max(1) as f32;
                        let mid_src = dw.saturating_sub(outer_k + edge_px).max(1) as f32;
                        outer_k as f32 + ((x - outer_k) as f32 + 0.5) / mid_dst * mid_src - 0.5
                    }
                } else if idx == 5 {
                    if x < edge_px {
                        x as f32
                    } else {
                        let mid_dst = btn_w.saturating_sub(outer_k + edge_px).max(1) as f32;
                        let mid_src = dw.saturating_sub(outer_k + edge_px).max(1) as f32;
                        edge_px as f32 + ((x - edge_px) as f32 + 0.5) / mid_dst * mid_src - 0.5
                    }
                } else if x < edge_l {
                    (src_l + x) as f32
                } else if x >= btn_w.saturating_sub(edge_r) {
                    src_r.saturating_sub(btn_w - x) as f32
                } else {
                    let mid_dst = btn_w.saturating_sub(edge_l + edge_r).max(1) as f32;
                    let mid_src = eff_dw.saturating_sub(edge_l + edge_r).max(1) as f32;
                    (src_l + edge_l) as f32 + ((x - edge_l) as f32 + 0.5) / mid_dst * mid_src - 0.5
                };
                let ui = (u.round().clamp(0.0, (dw - 1) as f32)) as usize;
                sample_col_aligned(
                    &donor.rgba,
                    dw,
                    dh,
                    u,
                    d_top[ui],
                    d_bot[ui],
                    env_top[gx as usize],
                    env_bot[gx as usize],
                    bay_h,
                    flat_bay,
                )
            };

            // Preserve the smooth lower outer housing frame on arched steel sidebars.
            if !flat_bay && !has_gap {
                let b_cut = (env_bot[gx as usize].round() as u32 + 2).min(bay_h);
                for y in b_cut..bay_h {
                    let p = pixel_at(&healed_bay, bay_w, gx, y);
                    col[y as usize] = [
                        f32::from(p[0]),
                        f32::from(p[1]),
                        f32::from(p[2]),
                        f32::from(p[3]),
                    ];
                }
            }

            for y in 0..bay_h {
                let off = ((y * span_w + x) * 4) as usize;
                let c = col[y as usize];
                plate[off] = clamp_u8(c[0]);
                plate[off + 1] = clamp_u8(c[1]);
                plate[off + 2] = clamp_u8(c[2]);
                plate[off + 3] = clamp_u8(c[3]);
            }
        }

        // Fill the native 1px chrome gap column between adjacent buttons (Allied).
        if has_gap && idx < 5 && span_w > 1 {
            let gx = (x0 + span_w - 1).min(bay_w.saturating_sub(1));
            if let Some((ref g_rgba, g_top, g_bot)) = gap_col {
                let col = sample_col_aligned(
                    g_rgba,
                    1,
                    bay_h,
                    0.0,
                    g_top,
                    g_bot,
                    env_top[gx as usize],
                    env_bot[gx as usize],
                    bay_h,
                    flat_bay,
                );
                for y in 0..bay_h {
                    let off = ((y * span_w + (span_w - 1)) * 4) as usize;
                    let c = col[y as usize];
                    plate[off] = clamp_u8(c[0]);
                    plate[off + 1] = clamp_u8(c[1]);
                    plate[off + 2] = clamp_u8(c[2]);
                    plate[off + 3] = clamp_u8(c[3]);
                }
            } else {
                for y in 0..bay_h {
                    let off = ((y * span_w + (span_w - 1)) * 4) as usize;
                    let left_a = plate[((y * span_w + (span_w - 2)) * 4 + 3) as usize];
                    if left_a >= 128 {
                        plate[off..off + 4].copy_from_slice(&[18, 28, 52, 255]);
                    }
                }
            }
        }

        plate
    });

    BlankBaySynthesis {
        plates,
        spans,
        bay_h,
        env_top,
        env_bot,
        flat_bay,
        has_gap,
    }
}

// ============================================================================
// 2. Icon Mask Extraction, Plate Transform Learning, & Native Icon Refitting
// ============================================================================

fn dilate1(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = mask.to_vec();
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] {
                continue;
            }
            if y > 0 {
                out[(y - 1) * w + x] = true;
            }
            if y + 1 < h {
                out[(y + 1) * w + x] = true;
            }
            if x > 0 {
                out[y * w + (x - 1)] = true;
            }
            if x + 1 < w {
                out[y * w + (x + 1)] = true;
            }
        }
    }
    out
}

fn erode1(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    if w < 3 || h < 3 {
        return out;
    }
    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            if mask[y * w + x]
                && mask[(y - 1) * w + x]
                && mask[(y + 1) * w + x]
                && mask[y * w + (x - 1)]
                && mask[y * w + (x + 1)]
            {
                out[y * w + x] = true;
            }
        }
    }
    out
}

/// Keep connected components belonging to the icon (large or central),
/// discarding isolated plate/texture speckles near the frame edge.
fn largest_central_components(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut visited = vec![false; w * h];
    let mut kept = vec![false; w * h];
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let mut stack = Vec::new();
    let mut comp = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !mask[idx] || visited[idx] {
                continue;
            }
            visited[idx] = true;
            stack.clear();
            comp.clear();
            stack.push((x, y));
            while let Some((px, py)) = stack.pop() {
                comp.push((px, py));
                let nbrs = [
                    (px.wrapping_sub(1), py, px > 0),
                    (px + 1, py, px + 1 < w),
                    (px, py.wrapping_sub(1), py > 0),
                    (px, py + 1, py + 1 < h),
                ];
                for (nx, ny, ok) in nbrs {
                    if ok {
                        let nidx = ny * w + nx;
                        if mask[nidx] && !visited[nidx] {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let sum_x: usize = comp.iter().map(|p| p.0).sum();
            let sum_y: usize = comp.iter().map(|p| p.1).sum();
            let mx = sum_x as f32 / comp.len() as f32;
            let my = sum_y as f32 / comp.len() as f32;
            let near_center =
                (mx - cx).abs() < w as f32 * 0.36 && (my - cy).abs() < h as f32 * 0.38;
            if comp.len() >= 16 || (comp.len() >= 6 && near_center) {
                for &(px, py) in &comp {
                    kept[py * w + px] = true;
                }
            }
        }
    }
    kept
}

struct IconMaskResult {
    mask: Vec<bool>,
    core: Vec<bool>,
    plate_changes: bool,
    w: usize,
    h: usize,
}

fn extract_icon_mask(frames: &[Option<RenderedChromeEntry>]) -> Option<IconMaskResult> {
    let f0 = frames.first().and_then(Option::as_ref)?;
    let f1 = frames.get(1).and_then(Option::as_ref)?;
    let f2 = frames.get(2).and_then(Option::as_ref)?;
    let w = f0.width.min(f1.width).min(f2.width) as usize;
    let h = f0.height.min(f1.height).min(f2.height) as usize;
    if w < 10 || h < 10 {
        return None;
    }

    let mut ring_d01_sum = 0.0f32;
    let mut ring_d02_sum = 0.0f32;
    let mut ring_sat2_sum = 0.0f32;
    let mut ring_count = 0u32;

    let mut sat0_interior = Vec::new();
    let mut d01 = vec![0.0f32; w * h];
    let mut d02 = vec![0.0f32; w * h];
    let mut sat0 = vec![0.0f32; w * h];
    let mut sat2 = vec![0.0f32; w * h];
    let mut lum0 = vec![0.0f32; w * h];
    let mut lum2 = vec![0.0f32; w * h];
    let mut interior = vec![false; w * h];
    let mut top_extended = vec![false; w * h];

    for y in 0..h {
        for x in 0..w {
            let p0 = entry_pixel(f0, x as u32, y as u32);
            let p1 = entry_pixel(f1, x as u32, y as u32);
            let p2 = entry_pixel(f2, x as u32, y as u32);
            let opaque = p0[3] >= 128 && p2[3] >= 128;
            let idx = y * w + x;
            let l01 = l1_rgb(p0, p1);
            let l02 = l1_rgb(p0, p2);
            let s0 = rgb_sat(f32::from(p0[0]), f32::from(p0[1]), f32::from(p0[2]));
            let s2 = rgb_sat(f32::from(p2[0]), f32::from(p2[1]), f32::from(p2[2]));
            d01[idx] = l01;
            d02[idx] = l02;
            sat0[idx] = s0;
            sat2[idx] = s2;
            lum0[idx] = luma_u8(p0);
            lum2[idx] = luma_u8(p2);

            if opaque && y + 2 < h && x >= 3 && x + 3 < w {
                top_extended[idx] = true;
                if y >= 2 {
                    interior[idx] = true;
                    sat0_interior.push(s0);
                }
            }
            let in_ring =
                opaque && y >= 4 && y + 5 < h && ((3..6).contains(&x) || (x + 6 >= w && x + 3 < w));
            if in_ring {
                ring_d01_sum += l01;
                ring_d02_sum += l02;
                ring_sat2_sum += s2;
                ring_count += 1;
            }
        }
    }

    let ring_f = ring_count.max(1) as f32;
    let plate_change_01 = ring_d01_sum / ring_f;
    let plate_change_02 = ring_d02_sum / ring_f;
    let plate_sat = ring_sat2_sum / ring_f;
    let sat0_p85 = percentile_f32(&sat0_interior, 0.85);

    // Low-saturation weathered plate with bright saturated emblem and active plate lift.
    // Preserve both the bright white specular rim AND the crisp 1px dark drop-shadow
    // outline adjacent to the emblem so icons stay razor-sharp on grey stone plates.
    // Allow saturated emblem pixels (and high-contrast rims/shadows relative to `f2`)
    // to extend into the top 2 rows (`top_extended`) so tall icons reaching `y = 0..1`
    // keep their full silhouette without pulling in neutral stone-roof highlights.
    if plate_sat < 30.0 && sat0_p85 > 90.0 && plate_change_01 >= 18.0 {
        let raw_gold: Vec<bool> = (0..w * h)
            .map(|i| top_extended[i] && sat0[i] > 65.0 && d02[i] >= 55.0)
            .collect();
        let gold = largest_central_components(&raw_gold, w, h);
        let gold_dil = dilate1(&gold, w, h);
        let core: Vec<bool> = (0..w * h)
            .map(|i| {
                gold[i]
                    || (gold_dil[i]
                        && top_extended[i]
                        && ((lum0[i] > 215.0
                            && d02[i] >= 65.0
                            && (interior[i] || lum0[i] - lum2[i] >= 45.0))
                            || (lum0[i] < 68.0
                                && d02[i] >= 50.0
                                && (interior[i] || lum2[i] - lum0[i] >= 30.0))))
            })
            .collect();
        let core_dil = dilate1(&core, w, h);
        let mask: Vec<bool> = (0..w * h)
            .map(|i| {
                core[i]
                    || (core_dil[i]
                        && top_extended[i]
                        && (sat0[i] > 45.0
                            || (lum0[i] > 205.0 && (interior[i] || lum0[i] - lum2[i] >= 45.0))
                            || (lum0[i] < 72.0 && (interior[i] || lum2[i] - lum0[i] >= 30.0)))
                        && d02[i] >= 45.0)
            })
            .collect();
        return Some(IconMaskResult {
            mask,
            core,
            plate_changes: true,
            w,
            h,
        });
    }

    if plate_change_01 < 18.0 {
        // Plate stays constant between idle and active (e.g. Soviet/Yuri steel keys):
        // `|f1 - f0|` isolates the icon with zero plate noise.
        let raw_core: Vec<bool> = (0..w * h).map(|i| interior[i] && d01[i] >= 38.0).collect();
        let mut core = largest_central_components(&raw_core, w, h);
        let core_count = core.iter().filter(|&&b| b).count();
        if core_count < 120 {
            let expanded: Vec<bool> = (0..w * h)
                .map(|i| interior[i] && (core[i] || ((sat0[i] - sat2[i]) > 28.0 && d02[i] >= 36.0)))
                .collect();
            core = largest_central_components(&expanded, w, h);
        }
        let core_dil = dilate1(&core, w, h);
        let mask: Vec<bool> = (0..w * h)
            .map(|i| core[i] || (core_dil[i] && interior[i] && d02[i] >= 48.0))
            .collect();
        Some(IconMaskResult {
            mask,
            core,
            plate_changes: false,
            w,
            h,
        })
    } else {
        // Plate brightens on active (e.g. Allied blue glass): `|f0 - f2|` isolates icon.
        let thr = (plate_change_02 * 2.2).max(55.0);
        let raw_core: Vec<bool> = (0..w * h).map(|i| interior[i] && d02[i] >= thr).collect();
        let core = largest_central_components(&raw_core, w, h);
        let core_dil = dilate1(&core, w, h);
        let mask: Vec<bool> = (0..w * h)
            .map(|i| core[i] || (core_dil[i] && interior[i] && d02[i] >= thr * 0.55))
            .collect();
        Some(IconMaskResult {
            mask,
            core,
            plate_changes: true,
            w,
            h,
        })
    }
}

fn learn_plate_transform(
    native_tabs: [&[Option<RenderedChromeEntry>]; 4],
    icon_masks: &[Option<IconMaskResult>; 4],
    target_frame: usize,
) -> Option<PlateTransform> {
    let mut xs: Vec<[f32; 3]> = Vec::new();
    let mut ys: Vec<[f32; 3]> = Vec::new();
    for tab_idx in [1usize, 2usize] {
        let frames = native_tabs[tab_idx];
        let Some(im) = icon_masks[tab_idx].as_ref() else {
            continue;
        };
        let Some(ft) = frames.get(target_frame).and_then(Option::as_ref) else {
            continue;
        };
        let Some(f2) = frames.get(2).and_then(Option::as_ref) else {
            continue;
        };
        let excluded = dilate1(&dilate1(&im.mask, im.w, im.h), im.w, im.h);
        for y in 3..im.h.saturating_sub(3) {
            for x in 3..im.w.saturating_sub(3) {
                if excluded[y * im.w + x] {
                    continue;
                }
                let p2 = entry_pixel(f2, x as u32, y as u32);
                let pt = entry_pixel(ft, x as u32, y as u32);
                if p2[3] < 128 || pt[3] < 128 || luma_u8(p2) < 48.0 {
                    continue;
                }
                xs.push([f32::from(p2[0]), f32::from(p2[1]), f32::from(p2[2])]);
                ys.push([f32::from(pt[0]), f32::from(pt[1]), f32::from(pt[2])]);
            }
        }
    }
    if xs.len() < 20 {
        return None;
    }
    let n = xs.len() as f32;
    let mean_abs_diff: f32 = xs
        .iter()
        .zip(ys.iter())
        .map(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs())
        .sum::<f32>()
        / (n * 3.0);
    if mean_abs_diff < 8.0 {
        return Some(PlateTransform::IDENTITY);
    }

    let mut gain = [1.0f32; 3];
    let mut bias = [0.0f32; 3];
    for c in 0..3 {
        let mx: f32 = xs.iter().map(|v| v[c]).sum::<f32>() / n;
        let my: f32 = ys.iter().map(|v| v[c]).sum::<f32>() / n;
        let var: f32 = xs.iter().map(|v| (v[c] - mx) * (v[c] - mx)).sum::<f32>() / n;
        if var > 25.0 {
            let cov: f32 = xs
                .iter()
                .zip(ys.iter())
                .map(|(a, b)| (a[c] - mx) * (b[c] - my))
                .sum::<f32>()
                / n;
            let g = (cov / var).clamp(0.45, 1.50);
            gain[c] = g;
            bias[c] = my - g * mx;
        } else {
            gain[c] = 1.0;
            bias[c] = my - mx;
        }
    }
    let mean_b_minus_r: f32 = xs.iter().map(|v| v[2] - v[0]).sum::<f32>() / n;
    Some(PlateTransform {
        enabled: true,
        gain,
        bias,
        blue_glass_only: mean_b_minus_r > 45.0,
    })
}

fn fallback_plate_transform(theme: SidebarTheme, frame_idx: usize) -> PlateTransform {
    match (theme, frame_idx) {
        (SidebarTheme::Allied, 1) => PlateTransform {
            enabled: true,
            gain: [0.73, 0.50, 1.04],
            bias: [83.0, 137.0, -12.0],
            blue_glass_only: true,
        },
        _ => PlateTransform::IDENTITY,
    }
}

fn apply_plate_transform(plate_rgba: &[u8], w: u32, h: u32, xf: PlateTransform) -> Vec<u8> {
    let mut out = plate_rgba.to_vec();
    if !xf.enabled {
        return out;
    }
    for y in 0..h {
        for x in 0..w {
            let off = ((y * w + x) * 4) as usize;
            if out[off + 3] < 128 {
                continue;
            }
            let r = f32::from(out[off]);
            let g = f32::from(out[off + 1]);
            let b = f32::from(out[off + 2]);
            let mut weight = ((rgb_luma(r, g, b) - 35.0) / 35.0).clamp(0.0, 1.0);
            if xf.blue_glass_only {
                let blue_w = (((b - r) - 18.0) / 28.0).clamp(0.0, 1.0);
                weight *= blue_w;
            }
            if weight <= 0.001 {
                continue;
            }
            let tr = (r * xf.gain[0] + xf.bias[0]).clamp(0.0, 255.0);
            let tg = (g * xf.gain[1] + xf.bias[1]).clamp(0.0, 255.0);
            let mut tb = (b * xf.gain[2] + xf.bias[2]).clamp(0.0, 255.0);
            if xf.blue_glass_only && b >= g {
                // Keep active cyan highlights blue-dominant rather than shifting
                // pale blue bevel pixels toward mint green when blue bias < 0.
                tb = tb.max(tg);
            }
            out[off] = clamp_u8(lerp_f32(r, tr, weight));
            out[off + 1] = clamp_u8(lerp_f32(g, tg, weight));
            out[off + 2] = clamp_u8(lerp_f32(b, tb, weight));
        }
    }
    out
}

fn extract_native_icon(
    frames: &[Option<RenderedChromeEntry>],
    im: &IconMaskResult,
    frame_idx: usize,
    debossed_dark_thr: f32,
) -> Option<ExtractedIcon> {
    let src = frames
        .get(frame_idx)
        .and_then(Option::as_ref)
        .or_else(|| frames.first().and_then(Option::as_ref))?;
    let f0 = frames.first().and_then(Option::as_ref)?;
    let f1 = frames.get(1).and_then(Option::as_ref)?;
    let f2 = frames.get(2).and_then(Option::as_ref)?;

    let mut min_cx = im.w;
    let mut max_cx = 0usize;
    let mut min_cy = im.h;
    let mut max_cy = 0usize;
    let mut core_count = 0usize;
    for y in 0..im.h {
        for x in 0..im.w {
            if im.core[y * im.w + x] {
                min_cx = min_cx.min(x);
                max_cx = max_cx.max(x);
                min_cy = min_cy.min(y);
                max_cy = max_cy.max(y);
                core_count += 1;
            }
        }
    }
    if core_count < 8 {
        return None;
    }

    let mut alpha = vec![0.0f32; im.w * im.h];
    for y in 0..im.h {
        for x in 0..im.w {
            let idx = y * im.w + x;
            if im.core[idx] {
                alpha[idx] = 1.0;
            } else if im.mask[idx] {
                let p0 = entry_pixel(f0, x as u32, y as u32);
                let p1 = entry_pixel(f1, x as u32, y as u32);
                let p2 = entry_pixel(f2, x as u32, y as u32);
                let ps = entry_pixel(src, x as u32, y as u32);
                let d = if im.plate_changes && matches!(frame_idx, 1 | 4) {
                    l1_rgb(p0, p2)
                } else if !im.plate_changes {
                    l1_rgb(p1, p0).max(l1_rgb(ps, p2) * 0.72)
                } else {
                    l1_rgb(ps, p2)
                };
                alpha[idx] = ((d - 25.0) / 80.0).clamp(0.0, 0.88);
            }
        }
    }

    let mut core_w = (max_cx - min_cx + 1) as u32;
    let core_h = (max_cy - min_cy + 1) as u32;
    let mut body_min_x = min_cx;
    let mut body_max_x = max_cx;
    if im.plate_changes {
        // On debossed dark-on-light emblems (e.g. Allied blue glass), exclude
        // asymmetric 1px bright specular bevel highlights on the +x side from
        // the horizontal core centroid while keeping them in the RGBA crop.
        let mut luma_diffs: Vec<f32> = Vec::with_capacity(core_count);
        for y in min_cy..=max_cy {
            for x in min_cx..=max_cx {
                if im.core[y * im.w + x] {
                    let p0 = entry_pixel(f0, x as u32, y as u32);
                    let p2 = entry_pixel(f2, x as u32, y as u32);
                    luma_diffs.push(luma_u8(p2) - luma_u8(p0));
                }
            }
        }
        if !luma_diffs.is_empty() && median_f32(&mut luma_diffs) > 15.0 {
            let mut d_min = im.w;
            let mut d_max = 0usize;
            let mut d_cnt = 0usize;
            for y in min_cy..=max_cy {
                for x in min_cx..=max_cx {
                    if im.core[y * im.w + x] {
                        let p0 = entry_pixel(f0, x as u32, y as u32);
                        let p2 = entry_pixel(f2, x as u32, y as u32);
                        if luma_u8(p2) - luma_u8(p0) > debossed_dark_thr {
                            d_min = d_min.min(x);
                            d_max = d_max.max(x);
                            d_cnt += 1;
                        }
                    }
                }
            }
            if d_cnt >= 8 && d_max >= d_min {
                body_min_x = d_min;
                body_max_x = d_max;
                core_w = (body_max_x - body_min_x + 1) as u32;
            }
        }
    }
    let mut x0 = min_cx.saturating_sub(1);
    let mut x1 = (max_cx + 2).min(im.w);
    let mut y0 = min_cy.saturating_sub(1);
    let mut y1 = (max_cy + 2).min(im.h);

    while y1 > y0 + 1 && (x0..x1).all(|x| alpha[y0 * im.w + x] < 0.25) {
        y0 += 1;
    }
    while y1 > y0 + 1 && (x0..x1).all(|x| alpha[(y1 - 1) * im.w + x] < 0.25) {
        y1 -= 1;
    }
    while x1 > x0 + 1 && (y0..y1).all(|y| alpha[y * im.w + x0] < 0.25) {
        x0 += 1;
    }
    while x1 > x0 + 1 && (y0..y1).all(|y| alpha[y * im.w + (x1 - 1)] < 0.25) {
        x1 -= 1;
    }

    let cw = (x1 - x0) as u32;
    let ch = (y1 - y0) as u32;
    let mut rgba = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let sx = x0 + x as usize;
            let sy = y0 + y as usize;
            let ps = entry_pixel(src, sx as u32, sy as u32);
            let off = ((y * cw + x) * 4) as usize;
            rgba[off] = ps[0];
            rgba[off + 1] = ps[1];
            rgba[off + 2] = ps[2];
            rgba[off + 3] = clamp_u8(alpha[sy * im.w + sx] * 255.0);
        }
    }

    let core_cx = 0.5 * ((body_min_x - x0) as f32 + (body_max_x - x0) as f32) + 0.5;
    let core_cy = 0.5 * ((min_cy - y0) as f32 + (max_cy - y0) as f32) + 0.5;
    let native_cy = 0.5 * (min_cy as f32 + max_cy as f32);

    Some(ExtractedIcon {
        rgba,
        width: cw,
        height: ch,
        core_w,
        core_h,
        core_cx,
        core_cy,
        native_cy,
    })
}

fn lanczos2(x: f32) -> f32 {
    let ax = x.abs();
    if ax < 1e-6 {
        return 1.0;
    }
    if ax >= 2.0 {
        return 0.0;
    }
    let px = PI * ax;
    (px.sin() / px) * ((px * 0.5).sin() / (px * 0.5))
}

/// Snap a desired scaled horizontal core width to the nearest integer with the
/// same parity as `inner_w` so symmetric emblems keep equal left/right margins
/// with crisp pixel boundaries instead of ±0.5px integer `ox` rounding drift.
fn snap_width_to_parity(desired: f32, inner_w: u32) -> u32 {
    if inner_w <= 2 {
        return inner_w.max(1);
    }
    let start = if inner_w & 1 == 1 { 1u32 } else { 2u32 };
    let mut best_w = start;
    let mut best_diff = f32::INFINITY;
    let mut cand = start;
    while cand <= inner_w {
        let diff = (cand as f32 - desired).abs();
        if diff < best_diff - 1e-5 {
            best_diff = diff;
            best_w = cand;
        }
        cand += 2;
    }
    best_w
}

/// Resample `src_rgba` (`sw × sh`) with premultiplied Lanczos-2 onto an
/// `inner_w × th` buffer whose horizontal samples are subpixel-aligned so
/// source coordinate `src_core_cx` lands identically on `dst_center_x`.
#[allow(clippy::too_many_arguments, reason = "subpixel resampling parameters")]
fn resample_premultiplied_lanczos2_centered(
    src_rgba: &[u8],
    sw: u32,
    sh: u32,
    inner_w: u32,
    th: u32,
    scale_x: f32,
    src_core_cx: f32,
    dst_center_x: f32,
) -> Vec<u8> {
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let tw_u = inner_w as usize;
    let th_u = th as usize;

    let mut pm = vec![[0.0f32; 4]; sw_u * sh_u];
    for i in 0..(sw_u * sh_u) {
        let a = f32::from(src_rgba[i * 4 + 3]) / 255.0;
        pm[i] = [
            f32::from(src_rgba[i * 4]) * a,
            f32::from(src_rgba[i * 4 + 1]) * a,
            f32::from(src_rgba[i * 4 + 2]) * a,
            a,
        ];
    }

    let sx = 1.0 / scale_x.max(1e-4);
    let sy = sh as f32 / th.max(1) as f32;
    let rad_x = 2.0 * sx.max(1.0);
    let rad_y = 2.0 * sy.max(1.0);
    let inv_sx = 1.0 / sx.max(1.0);
    let inv_sy = 1.0 / sy.max(1.0);

    // Horizontal pass directly onto the destination interior grid `0..inner_w`,
    // normalizing over the full kernel support (zero-padded outside `0..sw`) so
    // symmetric emblems produce bit-identical left/right margins.
    let mut tmp = vec![[0.0f32; 4]; sh_u * tw_u];
    for dx in 0..tw_u {
        let cx = src_core_cx + (dx as f32 - dst_center_x) * sx;
        if cx < -rad_x || cx > (sw_u as f32 - 1.0) + rad_x {
            continue;
        }
        let ix0 = (cx - rad_x).floor() as i32;
        let ix1 = (cx + rad_x).ceil() as i32;
        for y in 0..sh_u {
            let mut acc = [0.0f32; 4];
            let mut wsum = 0.0f32;
            for ix in ix0..=ix1 {
                let w = lanczos2((ix as f32 - cx) * inv_sx);
                if w != 0.0 {
                    wsum += w;
                    if ix >= 0 && (ix as usize) < sw_u {
                        let p = pm[y * sw_u + ix as usize];
                        acc[0] += p[0] * w;
                        acc[1] += p[1] * w;
                        acc[2] += p[2] * w;
                        acc[3] += p[3] * w;
                    }
                }
            }
            if wsum > 1e-6 {
                tmp[y * tw_u + dx] = [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum, acc[3] / wsum];
            }
        }
    }

    // Vertical pass (preserves vertical alignment verbatim across all factions).
    let mut out = vec![0u8; tw_u * th_u * 4];
    for dy in 0..th_u {
        let cy = (dy as f32 + 0.5) * sy - 0.5;
        let y0 = (cy - rad_y).floor().max(0.0) as usize;
        let y1 = ((cy + rad_y).ceil() as usize).min(sh_u.saturating_sub(1));
        for dx in 0..tw_u {
            let mut acc = [0.0f32; 4];
            let mut wsum = 0.0f32;
            for iy in y0..=y1 {
                let w = lanczos2((iy as f32 - cy) * inv_sy);
                if w != 0.0 {
                    let p = tmp[iy * tw_u + dx];
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                    acc[2] += p[2] * w;
                    acc[3] += p[3] * w;
                    wsum += w;
                }
            }
            if wsum > 1e-6 {
                let a = (acc[3] / wsum).clamp(0.0, 1.0);
                let off = (dy * tw_u + dx) * 4;
                if a > 0.16 {
                    out[off] = clamp_u8(acc[0] / wsum / a);
                    out[off + 1] = clamp_u8(acc[1] / wsum / a);
                    out[off + 2] = clamp_u8(acc[2] / wsum / a);
                    // Tighten fractional alpha transition so downscaled pixel-art
                    // icons keep crisp edges instead of muddy semi-transparent halos.
                    let sharp_a = ((a - 0.16) / 0.64).clamp(0.0, 1.0);
                    out[off + 3] = clamp_u8(sharp_a * 255.0);
                }
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments, reason = "icon placement coordinates")]
fn composite_resampled_icon(
    dst: &mut [u8],
    dst_w: u32,
    inner_left: u32,
    inner_right: u32,
    dst_h: u32,
    icon: &ExtractedIcon,
    scale: f32,
    center_x: f32,
    target_cy: f32,
    safe_top: i32,
    safe_bot: i32,
    round_half_up: bool,
    max_target_cw: Option<u32>,
) {
    let inner_w = inner_right.saturating_sub(inner_left).max(1);
    let desired_cw = icon.core_w.max(1) as f32 * scale;
    let target_cw = if let Some(cap) = max_target_cw {
        snap_width_to_parity(desired_cw.min(cap as f32), inner_w).min(cap)
    } else {
        snap_width_to_parity(desired_cw, inner_w)
    };
    let scale_x = target_cw as f32 / icon.core_w.max(1) as f32;
    let th = ((icon.height as f32 * scale).round() as u32)
        .max(1)
        .min((safe_bot - safe_top + 1).max(4) as u32);
    let dst_center_rel = center_x - inner_left as f32;
    let src_core_cx = icon.core_cx - 0.5;
    let resampled = resample_premultiplied_lanczos2_centered(
        &icon.rgba,
        icon.width,
        icon.height,
        inner_w,
        th,
        scale_x,
        src_core_cx,
        dst_center_rel,
    );

    let scaled_core_cy = icon.core_cy * (th as f32 / icon.height.max(1) as f32);
    let oy_exact = target_cy + 0.5 - scaled_core_cy;
    let mut oy = if round_half_up {
        (oy_exact - 0.5).ceil() as i32
    } else {
        oy_exact.round() as i32
    };
    if oy + th as i32 > safe_bot + 1 {
        oy = (safe_bot + 1 - th as i32).max(safe_top);
    }
    if oy < safe_top {
        oy = safe_top;
    }

    for ty in 0..th {
        let dy = oy + ty as i32;
        if dy < 0 || dy >= dst_h as i32 {
            continue;
        }
        for tx in 0..inner_w {
            let dx = inner_left + tx;
            if dx >= dst_w {
                continue;
            }
            let src_off = ((ty * inner_w + tx) * 4) as usize;
            let sa = f32::from(resampled[src_off + 3]) / 255.0;
            if sa <= 0.01 {
                continue;
            }
            let dst_off = ((dy as u32 * dst_w + dx) * 4) as usize;
            if dst[dst_off + 3] < 64 {
                continue;
            }
            for c in 0..3 {
                let d = f32::from(dst[dst_off + c]);
                let s = f32::from(resampled[src_off + c]);
                dst[dst_off + c] = clamp_u8(lerp_f32(d, s, sa));
            }
        }
    }
}

// ============================================================================
// 3. 3D Material Sampling & 4x4 Supersampled SDF Icon Shading
// ============================================================================

fn fallback_material(theme: SidebarTheme, frame_idx: usize) -> IconMaterial {
    match theme {
        SidebarTheme::Allied => match frame_idx {
            1 => IconMaterial {
                hi: [36.0, 138.0, 245.0],
                mid: [12.0, 104.0, 224.0],
                lo: [6.0, 62.0, 178.0],
                debossed: true,
                hologram: false,
                warm_gold_bevel: false,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: false,
                br_rim: [204.0, 248.0, 255.0],
            },
            3 => IconMaterial {
                hi: [14.0, 48.0, 168.0],
                mid: [4.0, 20.0, 118.0],
                lo: [0.0, 10.0, 74.0],
                debossed: true,
                hologram: false,
                warm_gold_bevel: false,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: false,
                br_rim: [124.0, 212.0, 255.0],
            },
            _ => IconMaterial {
                hi: [24.0, 72.0, 198.0],
                mid: [8.0, 36.0, 168.0],
                lo: [0.0, 18.0, 118.0],
                debossed: true,
                hologram: false,
                warm_gold_bevel: false,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: false,
                br_rim: [132.0, 216.0, 255.0],
            },
        },
        SidebarTheme::Soviet | SidebarTheme::Yuri => match frame_idx {
            1 => IconMaterial {
                hi: [255.0, 248.0, 112.0],
                mid: [255.0, 224.0, 20.0],
                lo: [216.0, 108.0, 12.0],
                debossed: false,
                hologram: false,
                warm_gold_bevel: true,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: true,
                br_rim: [235.0, 238.0, 250.0],
            },
            3 => IconMaterial {
                hi: [188.0, 24.0, 18.0],
                mid: [148.0, 6.0, 6.0],
                lo: [88.0, 0.0, 0.0],
                debossed: false,
                hologram: false,
                warm_gold_bevel: false,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: true,
                br_rim: [235.0, 238.0, 250.0],
            },
            _ => IconMaterial {
                hi: [244.0, 48.0, 38.0],
                mid: [212.0, 12.0, 14.0],
                lo: [128.0, 0.0, 4.0],
                debossed: false,
                hologram: false,
                warm_gold_bevel: false,
                tl_white_rim: false,
                tl_dark_br_white: false,
                br_plate_bright: true,
                br_rim: [235.0, 238.0, 250.0],
            },
        },
    }
}

fn sample_faction_3d_material(
    native_tabs: [&[Option<RenderedChromeEntry>]; 4],
    icon_masks: &[Option<IconMaskResult>; 4],
    frame_idx: usize,
) -> Option<IconMaterial> {
    // Prefer `tab01` (solid shield) for pure interior sampling; fall back to `tab00`.
    let (im, used_frames) = icon_masks[1]
        .as_ref()
        .map(|mask| (mask, native_tabs[1]))
        .or_else(|| icon_masks[0].as_ref().map(|mask| (mask, native_tabs[0])))?;
    let src = used_frames
        .get(frame_idx)
        .and_then(Option::as_ref)
        .or_else(|| used_frames.first().and_then(Option::as_ref))?;
    let f2 = used_frames.get(2).and_then(Option::as_ref)?;

    let core_count = im.core.iter().filter(|&&b| b).count();
    if core_count < 6 {
        return None;
    }
    let eroded = erode1(&im.core, im.w, im.h);
    let use_eroded = eroded.iter().filter(|&&b| b).count() >= 10;
    let body_mask = if use_eroded { &eroded } else { &im.core };

    let mut all_pts: Vec<[f32; 3]> = Vec::new();
    let mut in_pts: Vec<[f32; 3]> = Vec::new();
    for y in 0..im.h {
        for x in 0..im.w {
            let idx = y * im.w + x;
            if im.core[idx] {
                let p = entry_pixel(src, x as u32, y as u32);
                let rgb = [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])];
                all_pts.push(rgb);
                if body_mask[idx] {
                    in_pts.push(rgb);
                }
            }
        }
    }
    if all_pts.len() < 6 || in_pts.is_empty() {
        return None;
    }

    let filter_colorful = |pts: &[[f32; 3]], pct: f32, min_keep: usize| -> Vec<[f32; 3]> {
        let sats: Vec<f32> = pts.iter().map(|c| rgb_sat(c[0], c[1], c[2])).collect();
        if percentile_f32(&sats, 0.75) > 45.0 {
            let thr = percentile_f32(&sats, pct);
            let kept: Vec<[f32; 3]> = pts
                .iter()
                .zip(sats.iter())
                .filter(|&(_, &s)| s >= thr)
                .map(|(&c, _)| c)
                .collect();
            if kept.len() >= min_keep {
                return kept;
            }
        }
        pts.to_vec()
    };

    let mut all_filtered = filter_colorful(&all_pts, 0.25, 8);
    let mut in_filtered = filter_colorful(&in_pts, 0.30, 6);
    all_filtered.sort_by(|a, b| rgb_luma(a[0], a[1], a[2]).total_cmp(&rgb_luma(b[0], b[1], b[2])));
    in_filtered.sort_by(|a, b| rgb_luma(a[0], a[1], a[2]).total_cmp(&rgb_luma(b[0], b[1], b[2])));

    let mut col_lo = all_filtered[(all_filtered.len() * 8) / 100];
    let col_mid = in_filtered[(in_filtered.len() * 50) / 100];
    let col_hi = in_filtered[((in_filtered.len() - 1) * 90) / 100];

    let dil1 = dilate1(&im.core, im.w, im.h);
    let dil2 = dilate1(&dil1, im.w, im.h);
    let mut plate_luma_sum = 0.0f32;
    let mut plate_sat_sum = 0.0f32;
    let mut plate_count = 0u32;
    for y in 0..im.h {
        for x in 0..im.w {
            let idx = y * im.w + x;
            if dil2[idx] && !dil1[idx] {
                let p = entry_pixel(src, x as u32, y as u32);
                if p[3] >= 128 {
                    plate_luma_sum += luma_u8(p);
                    plate_sat_sum += rgb_sat(f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
                    plate_count += 1;
                }
            }
        }
    }
    let plate_luma = if plate_count > 0 {
        plate_luma_sum / plate_count as f32
    } else {
        140.0
    };
    let plate_sat = if plate_count > 0 {
        plate_sat_sum / plate_count as f32
    } else {
        0.0
    };
    let body_luma = rgb_luma(col_mid[0], col_mid[1], col_mid[2]);

    // Glowing cyan/teal hollow wireframe on dark neutral metallic plate.
    let hologram = plate_sat < 22.0
        && col_hi[1] > col_hi[0] + 55.0
        && col_hi[2] > col_hi[0] + 50.0
        && plate_luma < 155.0;

    // Sample bottom-right exterior rim & top-left interior/exterior edges.
    let mut br_pts: Vec<[f32; 3]> = Vec::new();
    let mut br_delta_sum = 0.0f32;
    let mut br_delta_count = 0u32;
    let mut tl_in_max_luma = 0.0f32;
    let mut tl_in_min_luma = 255.0f32;
    let mut br_in_max_luma = 0.0f32;

    for y in 0..im.h {
        for x in 0..im.w {
            let idx = y * im.w + x;
            if !im.core[idx] {
                let has_tl = (y > 0 && im.core[(y - 1) * im.w + x])
                    || (x > 0 && im.core[y * im.w + (x - 1)]);
                if has_tl {
                    let ps = entry_pixel(src, x as u32, y as u32);
                    if ps[3] >= 128 {
                        br_pts.push([f32::from(ps[0]), f32::from(ps[1]), f32::from(ps[2])]);
                        if !im.plate_changes {
                            let p2 = entry_pixel(f2, x as u32, y as u32);
                            let delta = ((f32::from(ps[0]) - f32::from(p2[0]))
                                + (f32::from(ps[1]) - f32::from(p2[1]))
                                + (f32::from(ps[2]) - f32::from(p2[2])))
                                / 3.0;
                            br_delta_sum += delta;
                            br_delta_count += 1;
                        }
                    }
                }
            } else {
                let touches_tl_outside = (y > 0 && !im.core[(y - 1) * im.w + x])
                    || (x > 0 && !im.core[y * im.w + (x - 1)]);
                if touches_tl_outside {
                    let ps = entry_pixel(src, x as u32, y as u32);
                    let l = luma_u8(ps);
                    tl_in_max_luma = tl_in_max_luma.max(l);
                    tl_in_min_luma = tl_in_min_luma.min(l);
                }
                let touches_br_outside = (y + 1 < im.h && !im.core[(y + 1) * im.w + x])
                    || (x + 1 < im.w && !im.core[y * im.w + (x + 1)]);
                if touches_br_outside {
                    let ps = entry_pixel(src, x as u32, y as u32);
                    br_in_max_luma = br_in_max_luma.max(luma_u8(ps));
                }
            }
        }
    }

    let br_delta_mean = if br_delta_count > 0 {
        br_delta_sum / br_delta_count as f32
    } else {
        0.0
    };
    let debossed = !hologram && body_luma < plate_luma - 18.0 && col_mid[2] > col_mid[0] + 55.0;

    let br_rim = if debossed {
        if !br_pts.is_empty() {
            br_pts
                .sort_by(|a, b| rgb_luma(a[0], a[1], a[2]).total_cmp(&rgb_luma(b[0], b[1], b[2])));
            br_pts[((br_pts.len() - 1) * 80) / 100]
        } else {
            [
                (col_hi[0] * 1.4 + 60.0).min(255.0),
                (col_hi[1] * 1.4 + 60.0).min(255.0),
                (col_hi[2] * 1.4 + 60.0).min(255.0),
            ]
        }
    } else {
        [235.0, 238.0, 250.0]
    };

    let warm_gold_bevel = !debossed
        && !hologram
        && col_hi[0] > 215.0
        && col_hi[1] > 190.0
        && col_hi[2] < 120.0
        && plate_luma > 130.0;
    if warm_gold_bevel && rgb_luma(col_lo[0], col_lo[1], col_lo[2]) > 145.0 {
        col_lo = [208.0, 96.0, 8.0];
    }

    // Detect embossed emblems framed by a crisp top-left black shadow outline
    // and a bright bottom-right white specular rim (e.g. stone-plate gold icons).
    let tl_dark_br_white = !debossed
        && !hologram
        && im.plate_changes
        && plate_sat < 30.0
        && tl_in_min_luma < 55.0
        && br_in_max_luma > 215.0;
    let tl_white_rim =
        !debossed && !hologram && !tl_dark_br_white && tl_in_max_luma > 235.0 && br_delta_mean <= 5.0;

    Some(IconMaterial {
        hi: col_hi,
        mid: col_mid,
        lo: col_lo,
        debossed,
        hologram,
        warm_gold_bevel,
        tl_white_rim,
        tl_dark_br_white,
        br_plate_bright: br_delta_mean > 5.0,
        br_rim,
    })
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

fn sd_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32) -> f32 {
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)
}

fn eval_sdf(icon: SdfIcon, px: f32, py: f32) -> f32 {
    let ax = px.abs();
    match icon {
        SdfIcon::Aircraft => {
            let fuse_w = if py < -0.22 {
                interp_piecewise(py, -0.94, -0.22, 0.04, 0.24)
            } else {
                interp_piecewise(py, -0.22, 0.88, 0.24, 0.16)
            };
            let d_fuse = (ax - fuse_w).max((-0.94 - py).max(py - 0.88));
            let le_y = interp_piecewise(ax, 0.12, 0.95, -0.40, 0.18);
            let te_y = interp_piecewise(ax, 0.12, 0.95, 0.26, 0.44);
            let d_wing = (le_y - py).max(py - te_y).max(ax - 0.95);
            let tle_y = interp_piecewise(ax, 0.10, 0.62, 0.46, 0.68);
            let tte_y = interp_piecewise(ax, 0.10, 0.62, 0.78, 0.88);
            let d_tail = (tle_y - py).max(py - tte_y).max(ax - 0.62);
            d_fuse.min(d_wing).min(d_tail)
        }
        SdfIcon::Anchor => {
            let d_ring = px.hypot(py + 0.70) - 0.19;
            let d_ring = d_ring.abs() - 0.105;
            let d_shaft = sd_box(px, py, 0.0, 0.16, 0.15, 0.68);
            let d_bar = sd_box(px, py, 0.0, -0.32, 0.50, 0.115);
            let r_arm = px.hypot((py - 0.06) * 1.02);
            let d_arc = ((r_arm - 0.72).abs() - 0.14).max(0.08 - py);
            let d_f1 = sd_segment(ax, py, 0.74, -0.06, 0.90, 0.22) - 0.09;
            let d_f2 = sd_segment(ax, py, 0.74, -0.06, 0.56, 0.18) - 0.08;
            let d_crown = sd_segment(ax, py, 0.0, 0.78, 0.0, 0.92) - 0.11;
            d_ring
                .min(d_shaft)
                .min(d_bar)
                .min(d_arc)
                .min(d_f1.min(d_f2))
                .min(d_crown)
        }
        // Fallback silhouettes for synthetic/blank test fixtures lacking real tab art.
        SdfIcon::Building => {
            let roof_w = interp_piecewise(py, -0.90, -0.10, 0.05, 0.94);
            let d_roof = (ax - roof_w).max((-0.90 - py).max(py + 0.10));
            let d_base = sd_box(px, py, 0.0, 0.48, 0.58, 0.42);
            d_roof.min(d_base)
        }
        SdfIcon::Defense => {
            let half_w = if py < -0.15 {
                0.86
            } else {
                interp_piecewise(py, -0.15, 0.90, 0.86, 0.04)
            };
            (ax - half_w).max((-0.88 - py).max(py - 0.90))
        }
        SdfIcon::Infantry => {
            let d_head = px.hypot(py + 0.66) - 0.26;
            let d_torso = sd_box(px, py, 0.0, -0.02, 0.34, 0.34);
            let d_arm = sd_box(ax, py, 0.50, -0.04, 0.12, 0.30);
            let d_leg = sd_box(ax, py, 0.20, 0.60, 0.14, 0.32);
            d_head.min(d_torso).min(d_arm).min(d_leg)
        }
        SdfIcon::Vehicle => {
            let d_barrel = sd_box(px, py, 0.0, -0.58, 0.13, 0.36);
            let d_hull = sd_box(px, py, 0.0, 0.14, 0.44, 0.56);
            let d_tread = sd_box(ax, py, 0.66, 0.16, 0.18, 0.62);
            d_barrel.min(d_hull).min(d_tread)
        }
    }
}

fn render_sculpted_sdf_icon(
    dst: &mut [u8],
    dst_w: u32,
    inner_left: u32,
    inner_right: u32,
    dst_h: u32,
    icon: SdfIcon,
    mat: IconMaterial,
    box_w: f32,
    box_h: f32,
    cx_override: f32,
    cy_override: f32,
) {
    let cx = cx_override;
    let cy = cy_override;
    let rx = (box_w * 0.5).max(1.0);
    let ry = (box_h * 0.5).max(1.0);
    let px_scale = 0.5 * (rx + ry);
    let offsets = [-0.375f32, -0.125, 0.125, 0.375];

    for y in 0..dst_h {
        let ny0 = (y as f32 - cy) / ry;
        for x in inner_left..inner_right.min(dst_w) {
            let off = ((y * dst_w + x) * 4) as usize;
            if dst[off + 3] < 128 {
                continue;
            }
            let nx0 = (x as f32 - cx) / rx;

            let mut hits = 0u32;
            for &oy in &offsets {
                let sy = ny0 + oy / ry;
                for &ox in &offsets {
                    if eval_sdf(icon, nx0 + ox / rx, sy) <= 0.0 {
                        hits += 1;
                    }
                }
            }
            let raw_cov = hits as f32 / 16.0;
            // Slightly tighten edge coverage so synthesized SDF emblems match
            // the crisp pixel-art sharpness of the native extracted icons.
            let cov = ((raw_cov - 0.10) / 0.78).clamp(0.0, 1.0);
            let d0 = eval_sdf(icon, nx0, ny0);
            let out_px = (d0 * px_scale).max(0.0);
            if cov <= 0.0 && out_px >= 1.5 {
                continue;
            }

            let eps = 0.07;
            let gx =
                (eval_sdf(icon, nx0 + eps, ny0) - eval_sdf(icon, nx0 - eps, ny0)) / (2.0 * eps);
            let gy =
                (eval_sdf(icon, nx0, ny0 + eps) - eval_sdf(icon, nx0, ny0 - eps)) / (2.0 * eps);
            let gn = gx.hypot(gy).max(1e-5);
            let lit_tl = -((gx / gn) * 0.707 + (gy / gn) * 0.707);
            let depth = (-d0 / 0.28).clamp(0.0, 1.0);

            let mut pr = f32::from(dst[off]);
            let mut pg = f32::from(dst[off + 1]);
            let mut pb = f32::from(dst[off + 2]);

            let ramp = |t: f32| -> [f32; 3] {
                if t < 0.5 {
                    let s = (t * 2.0).clamp(0.0, 1.0);
                    [
                        lerp_f32(mat.lo[0], mat.mid[0], s),
                        lerp_f32(mat.lo[1], mat.mid[1], s),
                        lerp_f32(mat.lo[2], mat.mid[2], s),
                    ]
                } else {
                    let s = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
                    [
                        lerp_f32(mat.mid[0], mat.hi[0], s),
                        lerp_f32(mat.mid[1], mat.hi[1], s),
                        lerp_f32(mat.mid[2], mat.hi[2], s),
                    ]
                }
            };

            if mat.debossed {
                let br_glow = (1.0 - out_px / 1.35).clamp(0.0, 1.0)
                    * ((-lit_tl - 0.05) / 0.75).clamp(0.0, 1.0)
                    * (1.0 - cov);
                let br_a = br_glow * 0.78;
                pr = lerp_f32(pr, mat.br_rim[0], br_a);
                pg = lerp_f32(pg, mat.br_rim[1], br_a);
                pb = lerp_f32(pb, mat.br_rim[2], br_a);

                let shade =
                    (0.50 - lit_tl * 0.36 * (1.0 - depth * 0.55) + depth * 0.12 + ny0 * 0.10)
                        .clamp(0.0, 1.0);
                let ic = ramp(shade);
                pr = lerp_f32(pr, ic[0], cov);
                pg = lerp_f32(pg, ic[1], cov);
                pb = lerp_f32(pb, ic[2], cov);
            } else if mat.hologram {
                let halo = (1.0 - out_px / 1.35).clamp(0.0, 1.0) * (1.0 - cov) * 0.42;
                pr *= 1.0 - halo;
                pg *= 1.0 - halo;
                pb *= 1.0 - halo;

                let contour = (1.0 - (-d0 / 0.24)).clamp(0.0, 1.0);
                let ic = [
                    lerp_f32(mat.lo[0] * 0.72, (mat.hi[0] * 1.12).min(255.0), contour),
                    lerp_f32(mat.lo[1] * 0.72, (mat.hi[1] * 1.12).min(255.0), contour),
                    lerp_f32(mat.lo[2] * 0.72, (mat.hi[2] * 1.12).min(255.0), contour),
                ];
                let eff_a = cov * (0.78 + 0.22 * contour);
                pr = lerp_f32(pr, ic[0], eff_a);
                pg = lerp_f32(pg, ic[1], eff_a);
                pb = lerp_f32(pb, ic[2], eff_a);
            } else {
                let tl_outer = (1.0 - out_px / 1.30).clamp(0.0, 1.0)
                    * ((lit_tl + 0.15) / 0.85).clamp(0.0, 1.0)
                    * (1.0 - cov);
                let br_outer = (1.0 - out_px / 1.35).clamp(0.0, 1.0)
                    * ((-lit_tl + 0.15) / 0.85).clamp(0.0, 1.0)
                    * (1.0 - cov);
                if mat.tl_dark_br_white {
                    // Crisp 1px top-left dark shadow outline + solid bright white
                    // bottom-right rim matching stone-plate embossed icons.
                    let tl_step = (1.0 - (out_px - 0.30).max(0.0) / 0.85).clamp(0.0, 1.0)
                        * ((lit_tl + 0.18) / 0.68).clamp(0.0, 1.0)
                        * (1.0 - cov);
                    let br_step = (1.0 - (out_px - 0.30).max(0.0) / 0.95).clamp(0.0, 1.0)
                        * ((-lit_tl + 0.18) / 0.68).clamp(0.0, 1.0)
                        * (1.0 - cov);
                    let dim = 1.0 - tl_step * 0.92;
                    pr *= dim;
                    pg *= dim;
                    pb *= dim;
                    let rim_w = br_step * 0.96;
                    pr = lerp_f32(pr, 252.0, rim_w);
                    pg = lerp_f32(pg, 252.0, rim_w);
                    pb = lerp_f32(pb, 248.0, rim_w);
                } else if mat.br_plate_bright {
                    let dim = 1.0 - tl_outer * 0.58;
                    pr = (pr * dim + br_outer * 72.0).clamp(0.0, 255.0);
                    pg = (pg * dim + br_outer * 72.0).clamp(0.0, 255.0);
                    pb = (pb * dim + br_outer * 72.0).clamp(0.0, 255.0);
                } else {
                    let dim = 1.0 - br_outer * 0.62;
                    pr = (pr * dim + tl_outer * 42.0).clamp(0.0, 255.0);
                    pg = (pg * dim + tl_outer * 42.0).clamp(0.0, 255.0);
                    pb = (pb * dim + tl_outer * 42.0).clamp(0.0, 255.0);
                }

                let dome = if mat.warm_gold_bevel {
                    let edge_bevel = (depth * 1.55).clamp(0.0, 1.0);
                    (0.05 + edge_bevel * 0.72 + lit_tl * 0.22 - ny0 * 0.08).clamp(0.0, 1.0)
                } else {
                    let edge_bevel = (depth * 1.35).clamp(0.0, 1.0);
                    (0.18 + edge_bevel * 0.52 + lit_tl * 0.30 - ny0 * 0.10).clamp(0.0, 1.0)
                };
                let mut ic = ramp(dome);
                if mat.tl_white_rim {
                    let tl_in_w = (1.0 - depth / 0.42).clamp(0.0, 1.0)
                        * ((lit_tl - 0.15) / 0.75).clamp(0.0, 1.0)
                        * 0.65;
                    ic[0] = lerp_f32(ic[0], 255.0, tl_in_w);
                    ic[1] = lerp_f32(ic[1], 255.0, tl_in_w);
                    ic[2] = lerp_f32(ic[2], 255.0, tl_in_w);
                }
                pr = lerp_f32(pr, ic[0], cov);
                pg = lerp_f32(pg, ic[1], cov);
                pb = lerp_f32(pb, ic[2], cov);
            }

            dst[off] = clamp_u8(pr);
            dst[off + 1] = clamp_u8(pg);
            dst[off + 2] = clamp_u8(pb);
        }
    }
}

/// Measure the visual horizontal interior `(left, right)` of a blank button
/// plate (excluding outer frames/troughs, neutral silver housing rims on blue
/// glass buttons, and vertical divider seams) by walking outward from center.
fn plate_interior_x(plate_rgba: &[u8], span_w: u32, btn_w: u32, bay_h: u32) -> (u32, u32) {
    if btn_w < 6 || bay_h < 6 {
        return (0, btn_w);
    }
    let y0 = (bay_h / 4).max(2);
    let y1 = (bay_h * 3 / 4).min(bay_h.saturating_sub(2));
    if y1 <= y0 {
        return (0, btn_w);
    }
    let mut col_lumas = vec![0.0f32; btn_w as usize];
    let mut col_blues = vec![0.0f32; btn_w as usize];
    for x in 0..btn_w {
        let mut lumas = Vec::new();
        let mut blues = Vec::new();
        for y in y0..=y1 {
            let p = pixel_at(plate_rgba, span_w, x, y);
            if p[3] >= 128 {
                lumas.push(luma_u8(p));
                blues.push(f32::from(p[2]) - f32::from(p[0]));
            }
        }
        col_lumas[x as usize] = if lumas.is_empty() {
            0.0
        } else {
            median_f32(&mut lumas)
        };
        col_blues[x as usize] = if blues.is_empty() {
            0.0
        } else {
            median_f32(&mut blues)
        };
    }
    let q1 = (btn_w / 4) as usize;
    let q3 = (((btn_w * 3) / 4) as usize).max(q1 + 1);
    let mut mid_samples = col_lumas[q1..q3].to_vec();
    let mid_luma = median_f32(&mut mid_samples);
    if mid_luma < 30.0 {
        return (0, btn_w);
    }
    let mut mid_blue_samples = col_blues[q1..q3].to_vec();
    let is_blue_glass = median_f32(&mut mid_blue_samples) > 40.0;
    let dark_thr = (mid_luma * 0.48).clamp(28.0, 125.0);
    let is_border = |x: usize| -> bool {
        if is_blue_glass {
            // Exclude neutral silver housing edges and near-black drop-shadow
            // borders while keeping bright/shaded blue glass bevels symmetric
            // across all 4 middle buttons.
            col_blues[x] < 32.0 || col_lumas[x] < 42.0
        } else {
            col_lumas[x] < dark_thr
        }
    };
    let mid = (btn_w / 2) as usize;
    let max_left_cut = (btn_w / 3) as usize;
    let min_right_cut = btn_w.saturating_sub(btn_w / 3) as usize;

    let mut left = 0u32;
    for x in (0..mid).rev() {
        if x < max_left_cut && is_border(x) {
            left = (x + 1) as u32;
            break;
        }
    }
    let mut right = btn_w;
    for x in (mid + 1)..(btn_w as usize) {
        if x >= min_right_cut && is_border(x) {
            right = x as u32;
            break;
        }
    }
    if right.saturating_sub(left) < 8 {
        (0, btn_w)
    } else {
        (left, right)
    }
}

/// Measure the true vertical bounds `(face_top, face_bot)` (in tab-local `y`
/// coordinates, where `face_top < 0` when an outer curved steel key extends
/// above `tab_y` into `side1.shp`) around column `col_x` (`global_x` in `side1`).
#[allow(clippy::too_many_arguments, reason = "side1 + blank plate coordinates")]
fn measure_curved_key_vertical_bounds(
    side1: &RenderedChromeEntry,
    tab_y: u32,
    blank_rgba: &[u8],
    blank_w: u32,
    blank_h: u32,
    col_x: u32,
    global_x: u32,
) -> Option<(i32, i32)> {
    if blank_w == 0 || blank_h < 10 || side1.width == 0 || tab_y >= side1.height {
        return None;
    }
    let mut tops = Vec::with_capacity(3);
    let mut bots = Vec::with_capacity(3);
    for d in -1..=1i32 {
        let bx_i = col_x as i32 + d;
        let gx_i = global_x as i32 + d;
        if bx_i < 0
            || bx_i >= blank_w as i32
            || gx_i < 0
            || gx_i >= side1.width as i32
        {
            continue;
        }
        let bx = bx_i as u32;
        let gx = gx_i as u32;

        let mut max_l = 0.0f32;
        let mut sat_sum = 0.0f32;
        let mut sat_cnt = 0u32;
        let mid_y0 = blank_h / 3;
        let mid_y1 = (blank_h * 2) / 3;
        for y in 0..blank_h {
            let p = pixel_at(blank_rgba, blank_w, bx, y);
            if p[3] >= 128 {
                max_l = max_l.max(luma_u8(p));
                if y >= mid_y0 && y < mid_y1 {
                    let hi = p[0].max(p[1]).max(p[2]);
                    let lo = p[0].min(p[1]).min(p[2]);
                    sat_sum += f32::from(hi - lo);
                    sat_cnt += 1;
                }
            }
        }
        if max_l < 45.0 {
            continue;
        }
        let ref_sat = if sat_cnt > 0 {
            sat_sum / sat_cnt as f32
        } else {
            0.0
        };

        // Include any brighter highlight ridge inside `side1` directly above `tab_y`.
        let mut s1_max = max_l;
        let max_up = tab_y.min(12);
        for dy in 1..=max_up {
            let p = entry_pixel(side1, gx, tab_y - dy);
            if p[3] < 128 {
                break;
            }
            let l = luma_u8(p);
            if l < 42.0 {
                break;
            }
            s1_max = s1_max.max(l);
        }
        let thr_top = (s1_max * 0.48).max(42.0);
        let Some(top_in_tab) = (0..blank_h).find(|&y| {
            let p = pixel_at(blank_rgba, blank_w, bx, y);
            p[3] >= 128 && luma_u8(p) >= thr_top
        }) else {
            continue;
        };

        // When the key face reaches the top edge of the tab SHP (`y <= 1`),
        // trace continuously upward into `side1.shp` until the dark trough.
        let face_top = if top_in_tab <= 1 {
            let mut y = tab_y;
            while y > 0 && (tab_y - y) < 12 {
                let p = entry_pixel(side1, gx, y - 1);
                if p[3] >= 128 && luma_u8(p) >= thr_top {
                    y -= 1;
                } else {
                    break;
                }
            }
            y as i32 - tab_y as i32
        } else {
            top_in_tab as i32
        };

        // Walk downward from the key interior until hitting the dark groove or
        // warm metallic bottom housing rim below a neutral steel key face.
        let thr_bot = (max_l * 0.24).clamp(36.0, 48.0);
        let bot_start = (top_in_tab + 4).max(blank_h / 3).min(blank_h - 1);
        let mut face_bot = bot_start as i32;
        for y in bot_start..blank_h {
            let p = pixel_at(blank_rgba, blank_w, bx, y);
            let is_gold_rim =
                ref_sat < 22.0 && (i32::from(p[0].min(p[1])) - i32::from(p[2])) >= 25;
            if p[3] >= 128 && luma_u8(p) >= thr_bot && !is_gold_rim {
                face_bot = y as i32;
            } else {
                break;
            }
        }
        if face_bot - face_top >= 10 {
            tops.push(face_top);
            bots.push(face_bot);
        }
    }
    if tops.is_empty() {
        return None;
    }
    tops.sort_unstable();
    bots.sort_unstable();
    Some((tops[tops.len() / 2], bots[bots.len() / 2]))
}

type CurvedKeyVerticalPlan = ([f32; 6], [(i32, i32); 6]);

/// For curved continuous-arch keys (`!flat_bay && !has_gap`), derive per-tab
/// vertical icon centers and unclipped safe bounds by geometrically centering
/// each key inside its true full `side1`+tab face, averaging symmetric pairs
/// `(i, 5 - i)` and rounding half-pixel ties upward (smaller `y`).
#[allow(clippy::too_many_arguments, reason = "curved bay geometry inputs")]
fn curved_key_vertical_plan(
    side1: Option<(&RenderedChromeEntry, u32, u32)>,
    extracted: &[[Option<ExtractedIcon>; 5]; 4],
    bay: &BlankBaySynthesis,
    plate_inner_xs: [(u32, u32); 6],
    side_margin: f32,
    target_max_h: f32,
    uniform_scale: f32,
    base_sdf_h: f32,
) -> Option<CurvedKeyVerticalPlan> {
    let (s1, tab_x, tab_y) = side1?;

    let mut face_bounds = [(0i32, 0i32); 6];
    let mut raw_mids = [0.0f32; 6];
    for i in 0..6usize {
        let (x0, span_w) = bay.spans[i];
        let (il, ir) = plate_inner_xs[i];
        let bx = (il + ir) / 2;
        let gx = tab_x + x0 + bx;
        let (ft, fb) = measure_curved_key_vertical_bounds(
            s1,
            tab_y,
            &bay.plates[i],
            span_w,
            bay.bay_h,
            bx,
            gx,
        )?;
        face_bounds[i] = (ft, fb);
        raw_mids[i] = 0.5 * (ft + fb) as f32;
    }

    let mut target_cys = [0.0f32; 6];
    let mut safe_bounds = [(0i32, 0i32); 6];
    for i in 0..6usize {
        let (ft, fb) = face_bounds[i];
        let (il, ir) = plate_inner_xs[i];
        let inner_w = ir.saturating_sub(il).max(1);
        let safe_top = if ft < 0 { 0 } else { ft + 1 };
        let safe_bot = fb.min(bay.bay_h as i32 - 1).max(safe_top + 11);
        let mw = (inner_w as f32 - side_margin).max(11.0);
        let mh = target_max_h.min((safe_bot - safe_top + 1).max(12) as f32);

        let icon_h = if i < 4
            && let Some(ic) = extracted[i][0].as_ref()
        {
            let s_fit = (mw / ic.core_w.max(1) as f32).min(mh / ic.core_h.max(1) as f32);
            (ic.core_h as f32 * s_fit.min(uniform_scale)).min(mh)
        } else {
            let extent_norm = if i == 5 { 0.90 } else { 1.0 };
            let sdf_h = mh.min(base_sdf_h * extent_norm);
            let visual_span = if i == 5 { 1.015 } else { 0.91 };
            (sdf_h * visual_span).min(mh)
        };

        let avg_mid = 0.5 * (raw_mids[i] + raw_mids[5 - i]);
        let sym_cy = if (avg_mid.rem_euclid(1.0) - 0.5).abs() < 1e-4 {
            avg_mid.floor()
        } else {
            avg_mid
        };

        let half_h = (icon_h - 1.0) * 0.5;
        let min_cy = safe_top as f32 + half_h;
        let max_cy = (safe_bot as f32 - half_h).max(min_cy);
        target_cys[i] = sym_cy.clamp(min_cy, max_cy);
        safe_bounds[i] = (safe_top, safe_bot);
    }

    Some((target_cys, safe_bounds))
}

/// Interpolate the original artist's vertical icon centerline across the 6 tab
/// positions and mirror-symmetrize `(u, 1 - u)` so left/right halves follow an
/// identical balanced arc (flat on flat bays, smooth convex/concave arc on
/// arched bays) with zero vertical zig-zagging.
fn symmetric_native_cy_curve(
    extracted: &[[Option<ExtractedIcon>; 5]; 4],
    spans: [(u32, u32); 6],
    plate_inner_xs: [(u32, u32); 6],
    tab_w: u32,
    pitch: u32,
) -> Option<[f32; 6]> {
    let bay_w = (pitch * 3 + tab_w).max(1) as f32;
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(4);
    for (t, tab) in extracted.iter().enumerate() {
        if let Some(ic) = tab[0].as_ref() {
            let u = ((t as u32 * pitch) as f32 + tab_w as f32 * 0.5) / bay_w;
            pts.push((u, ic.native_cy));
        }
    }
    if pts.len() < 2 {
        return None;
    }
    let sample = |u: f32| -> f32 {
        if u <= pts[0].0 {
            return pts[0].1;
        }
        let last = pts.len() - 1;
        if u >= pts[last].0 {
            return pts[last].1;
        }
        for seg in pts.windows(2) {
            if u >= seg[0].0 && u <= seg[1].0 {
                let span = (seg[1].0 - seg[0].0).max(1e-5);
                return lerp_f32(seg[0].1, seg[1].1, (u - seg[0].0) / span);
            }
        }
        pts[last].1
    };
    Some(std::array::from_fn(|i| {
        let (x0, _) = spans[i];
        let (il, ir) = plate_inner_xs[i];
        let cx_bay = x0 as f32 + 0.5 * (il as f32 + ir as f32);
        let u = (cx_bay / bay_w).clamp(0.0, 1.0);
        0.5 * (sample(u) + sample(1.0 - u))
    }))
}

/// Detect dark horizontal bottom-border rows that open up into the plate
/// surface on active frames (e.g. folder-tab style stone bars where `f2` is
/// pure black across rows 23..24 while `f1` fills them with warm stone).
fn detect_active_open_bottom_rows(
    native_tabs: [&[Option<RenderedChromeEntry>]; 4],
    bay_h: u32,
) -> Option<(u32, u32)> {
    let start_y = (bay_h * 2) / 3;
    if bay_h < 10 || start_y + 1 >= bay_h {
        return None;
    }
    let mut open_rows = Vec::new();
    for y in start_y..bay_h.saturating_sub(1) {
        let mut votes = 0u32;
        for frames in native_tabs {
            let (Some(f1), Some(f2)) = (
                frames.get(1).and_then(Option::as_ref),
                frames.get(2).and_then(Option::as_ref),
            ) else {
                continue;
            };
            let w = f1.width.min(f2.width);
            if w < 10 || y >= f1.height || y >= f2.height {
                continue;
            }
            let x0 = 4u32;
            let x1 = w.saturating_sub(4);
            let mut l1_sum = 0.0f32;
            let mut l2_sum = 0.0f32;
            let mut cnt = 0u32;
            for x in x0..x1 {
                let p1 = entry_pixel(f1, x, y);
                let p2 = entry_pixel(f2, x, y);
                if p1[3] >= 128 && p2[3] >= 128 {
                    l1_sum += luma_u8(p1);
                    l2_sum += luma_u8(p2);
                    cnt += 1;
                }
            }
            if cnt >= 6 {
                let m1 = l1_sum / cnt as f32;
                let m2 = l2_sum / cnt as f32;
                if m2 < 20.0 && m1 > 75.0 && (m1 - m2) >= 60.0 {
                    votes += 1;
                }
            }
        }
        if votes >= 3 {
            open_rows.push(y);
        }
    }
    if open_rows.is_empty() {
        None
    } else {
        Some((open_rows[0], *open_rows.last().unwrap()))
    }
}

/// Detect a solid dark horizontal bottom bar inside a flat blank plate (e.g.
/// stone-wall bottom rule) so icons stay vertically centered above it.
fn detect_flat_dark_bottom_bar(
    plate_rgba: &[u8],
    span_w: u32,
    inner_left: u32,
    inner_right: u32,
    bay_h: u32,
) -> Option<u32> {
    if inner_right <= inner_left + 4 || bay_h < 12 {
        return None;
    }
    let start_y = (bay_h * 2) / 3;
    for y in start_y..bay_h {
        let mut lsum = 0.0f32;
        let mut cnt = 0u32;
        for x in (inner_left + 1)..(inner_right - 1) {
            let p = pixel_at(plate_rgba, span_w, x, y);
            if p[3] >= 128 {
                lsum += luma_u8(p);
                cnt += 1;
            }
        }
        if cnt >= 4 && (lsum / cnt as f32) < 22.0 {
            return Some(y);
        }
    }
    None
}

// ============================================================================
// 4. Public Entrypoints: Synthesize `[6][5]` Tabs & Matching `side1.shp`
// ============================================================================

/// Synthesize all `[6][5]` button frames from the 4 loaded native tab SHPs and
/// (when available) `side1.shp` for exact 1px inter-button chrome gaps.
/// `native_tabs` holds `[tab00, tab01, tab02, tab03]`, each sliced by frame.
/// Returns `None` if blank frames are unavailable.
pub(super) fn synthesize(
    theme: SidebarTheme,
    pitch: u32,
    native_tabs: [&[Option<RenderedChromeEntry>]; 4],
    side1: Option<(&RenderedChromeEntry, u32, u32)>,
) -> Option<[[RenderedChromeEntry; 5]; 6]> {
    fn blank_of(frames: &[Option<RenderedChromeEntry>]) -> Option<&RenderedChromeEntry> {
        frames
            .get(2)
            .and_then(Option::as_ref)
            .or_else(|| frames.first().and_then(Option::as_ref))
    }
    let blanks = [
        blank_of(native_tabs[0])?,
        blank_of(native_tabs[1])?,
        blank_of(native_tabs[2])?,
        blank_of(native_tabs[3])?,
    ];
    if blanks
        .iter()
        .any(|b| b.width < 8 || b.height < 8 || !has_valid_rgba(b))
    {
        return None;
    }
    let side1 = side1.filter(|(s1, _, _)| s1.width > 0 && s1.height > 0 && has_valid_rgba(s1));
    let bay = build_six_blank_plates(blanks, pitch.max(1), side1);
    let icon_masks: [Option<IconMaskResult>; 4] =
        std::array::from_fn(|t| extract_icon_mask(native_tabs[t]));

    let plate_xfs: [PlateTransform; 5] = [
        PlateTransform::IDENTITY,
        learn_plate_transform(native_tabs, &icon_masks, 1)
            .unwrap_or_else(|| fallback_plate_transform(theme, 1)),
        PlateTransform::IDENTITY,
        learn_plate_transform(native_tabs, &icon_masks, 3)
            .unwrap_or_else(|| fallback_plate_transform(theme, 3)),
        learn_plate_transform(native_tabs, &icon_masks, 4)
            .unwrap_or_else(|| fallback_plate_transform(theme, 4)),
    ];
    let mats: [Option<IconMaterial>; 5] = std::array::from_fn(|f| {
        (f != 2).then(|| {
            sample_faction_3d_material(native_tabs, &icon_masks, f)
                .unwrap_or_else(|| fallback_material(theme, f))
        })
    });

    // Extract native artist icons for tabs 0..4 across the 4 non-blank states.
    // On Allied debossed blue-glass tabs (`bay.has_gap`), use a 20.0 luma-diff
    // floor so a faint single-pixel edge speck on Tab 1 (Shield) does not
    // inflate `core_w` or skew its centroid; other factions keep 15.0 verbatim.
    let debossed_dark_thr = if bay.has_gap { 20.0 } else { 15.0 };
    let extracted: [[Option<ExtractedIcon>; 5]; 4] = std::array::from_fn(|t| {
        std::array::from_fn(|f| {
            if f == 2 {
                None
            } else {
                icon_masks[t]
                    .as_ref()
                    .and_then(|im| extract_native_icon(native_tabs[t], im, f, debossed_dark_thr))
            }
        })
    });

    // Measure the true visual horizontal interior `(left, right)` of each
    // synthesized blank plate so icons sit dead-center inside their box
    // without touching vertical seams or outer frame rails.
    let plate_inner_xs: [(u32, u32); 6] = std::array::from_fn(|tab_idx| {
        let (_, span_w) = bay.spans[tab_idx];
        let btn_w = if bay.has_gap && tab_idx < 5 {
            span_w.saturating_sub(1).max(1)
        } else {
            span_w
        };
        plate_interior_x(&bay.plates[tab_idx], span_w, btn_w, bay.bay_h)
    });
    let active_open_bottom = detect_active_open_bottom_rows(native_tabs, bay.bay_h);

    // Compute ONE unified optical scale across tabs 0..4 so all 4 native icons
    // preserve the original artist's relative proportions (no inflated Shield or
    // shrunken Building) while staying crisp and cleanly cushioned inside the
    // narrowest 6-tab interior button width.
    let min_inner_w = plate_inner_xs
        .iter()
        .map(|&(l, r)| r.saturating_sub(l) as f32)
        .fold(f32::INFINITY, f32::min)
        .max(12.0);
    let side_margin = 2.5f32;
    let common_max_w = (min_inner_w - side_margin).max(11.0);
    let target_max_h = if bay.has_gap { 15.5f32 } else { 17.5f32 };
    let scale_cap = if bay.has_gap { 0.85f32 } else { 0.96f32 };

    let mut nat_scales: Vec<f32> = Vec::with_capacity(4);
    for tab in &extracted {
        if let Some(ic) = tab[0].as_ref()
            && ic.core_w > 0
            && ic.core_h > 0
        {
            nat_scales.push((common_max_w / ic.core_w as f32).min(target_max_h / ic.core_h as f32));
        }
    }
    let uniform_scale = if nat_scales.is_empty() {
        scale_cap
    } else {
        let min_s = nat_scales.iter().copied().fold(f32::INFINITY, f32::min);
        let mut sorted = nat_scales.clone();
        let med_s = median_f32(&mut sorted);
        min_s.max(med_s * 0.92).min(scale_cap)
    };

    // Measure median rendered core height of extracted tabs 0..4 so Aircraft &
    // Anchor match their 4 native peers' exact optical size.
    let mut rendered_heights: Vec<f32> = Vec::with_capacity(4);
    for (idx, tab) in extracted.iter().enumerate() {
        if let Some(ic) = tab[0].as_ref() {
            let (il, ir) = plate_inner_xs[idx];
            let mw = (ir.saturating_sub(il) as f32 - side_margin).max(11.0);
            let s_fit = (mw / ic.core_w.max(1) as f32).min(target_max_h / ic.core_h.max(1) as f32);
            rendered_heights.push(ic.core_h as f32 * s_fit.min(uniform_scale));
        }
    }
    let base_sdf_h = if rendered_heights.is_empty() {
        if bay.has_gap { 14.5 } else { 16.0 }
    } else {
        let med_h = median_f32(&mut rendered_heights);
        if bay.has_gap {
            med_h.clamp(13.5, 15.2)
        } else {
            med_h.clamp(14.5, 16.8)
        }
    };

    // Derive a mirror-symmetric vertical centerline for all 6 tabs:
    // - On curved continuous-arch keys (`!flat_bay && !has_gap`) with `side1`
    //   available, geometrically center each key inside its true full `side1`+tab
    //   face (averaging symmetric pairs and rounding half-pixel ties upward).
    // - On flat bays, blue-glass arch bays (Allied, stone-plate, or cylindrical
    //   roller layouts), or when `side1` is unavailable, keep the native icon
    //   centerline curve with the mirror-symmetrized arch-envelope midpoint as
    //   fallback.
    let curved_plan = if !bay.flat_bay && !bay.has_gap {
        curved_key_vertical_plan(
            side1,
            &extracted,
            &bay,
            plate_inner_xs,
            side_margin,
            target_max_h,
            uniform_scale,
            base_sdf_h,
        )
    } else {
        None
    };
    let target_cys: [f32; 6] = if let Some((cys, _)) = curved_plan {
        cys
    } else {
        symmetric_native_cy_curve(
            &extracted,
            bay.spans,
            plate_inner_xs,
            blanks[0].width.max(1),
            pitch.max(1),
        )
        .unwrap_or_else(|| {
            let raw_cys: [f32; 6] = std::array::from_fn(|i| {
                let (x0, _) = bay.spans[i];
                let (il, ir) = plate_inner_xs[i];
                let gx = ((x0 + (il + ir) / 2) as usize).min(bay.env_top.len().saturating_sub(1));
                0.5 * (bay.env_top[gx] + bay.env_bot[gx])
            });
            std::array::from_fn(|i| 0.5 * (raw_cys[i] + raw_cys[5 - i]))
        })
    };

    let fallback_sdfs = [
        SdfIcon::Building,
        SdfIcon::Defense,
        SdfIcon::Infantry,
        SdfIcon::Vehicle,
        SdfIcon::Aircraft,
        SdfIcon::Anchor,
    ];

    let out = std::array::from_fn(|tab_idx| {
        let (x0, span_w) = bay.spans[tab_idx];
        let (inner_left, inner_right) = plate_inner_xs[tab_idx];
        let inner_w = inner_right.saturating_sub(inner_left).max(1);
        let p2 = &bay.plates[tab_idx];
        let mid_gx = (x0 + (inner_left + inner_right) / 2)
            .min(bay.env_top.len().saturating_sub(1) as u32) as usize;
        let (safe_top, safe_bot) = if let Some((_, bounds)) = curved_plan {
            bounds[tab_idx]
        } else if bay.flat_bay {
            let dark_bot =
                detect_flat_dark_bottom_bar(p2, span_w, inner_left, inner_right, bay.bay_h);
            if let Some(bar_y) = dark_bot {
                (2i32, bar_y.saturating_sub(2) as i32)
            } else {
                (3i32, bay.bay_h as i32 - 4)
            }
        } else if bay.has_gap {
            // On arched blue glass buttons the dark bottom glass extends to
            // `bay_h - 2`, below `env_bot`; keep 2px inside top rim and 1px
            // above the bottom drop-shadow row.
            (
                (bay.env_top[mid_gx].round() as i32 + 2).max(2),
                bay.bay_h as i32 - 2,
            )
        } else {
            (
                bay.env_top[mid_gx].round() as i32 + 1,
                bay.env_bot[mid_gx].round() as i32 - 1,
            )
        };

        let center_x = inner_left as f32 + (inner_w as f32 - 1.0) * 0.5;
        let mut target_cy = target_cys[tab_idx];
        if bay.has_gap {
            if tab_idx == 4 {
                target_cy -= 1.0;
            } else if tab_idx == 5 {
                target_cy += 1.0;
            }
        }
        let mw = (inner_w as f32 - side_margin).max(11.0);
        let mh = target_max_h.min((safe_bot - safe_top + 1).max(12) as f32);

        std::array::from_fn(|frame_idx| {
            if frame_idx == 2 {
                return RenderedChromeEntry {
                    indices: vec![0u8; (span_w * bay.bay_h) as usize],
                    rgba: p2.clone(),
                    width: span_w,
                    height: bay.bay_h,
                };
            }
            let mut rgba = apply_plate_transform(p2, span_w, bay.bay_h, plate_xfs[frame_idx]);
            // Keep the native 1px chrome gap column unchanged across active/flash states.
            if bay.has_gap && tab_idx < 5 && span_w > 1 {
                for y in 0..bay.bay_h {
                    let off = ((y * span_w + (span_w - 1)) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&p2[off..off + 4]);
                }
            }
            // Open bottom dark rule on active frames when native art does (e.g.
            // folder-tab style stone bars that merge the selected tab downward).
            if matches!(frame_idx, 1 | 4)
                && let Some((open_y0, open_y1)) = active_open_bottom
                && open_y0 > 0
                && open_y1 + 1 < bay.bay_h
            {
                let top_y = open_y0 - 1;
                let bot_y = open_y1 + 1;
                let span_y = (bot_y - top_y) as f32;
                for x in inner_left..inner_right.min(span_w) {
                    let pt = pixel_at(&rgba, span_w, x, top_y);
                    let pb = pixel_at(&rgba, span_w, x, bot_y);
                    if pt[3] < 128 || pb[3] < 128 {
                        continue;
                    }
                    for y in open_y0..=open_y1 {
                        let t = (y - top_y) as f32 / span_y;
                        let off = ((y * span_w + x) * 4) as usize;
                        for c in 0..3 {
                            rgba[off + c] =
                                clamp_u8(lerp_f32(f32::from(pt[c]), f32::from(pb[c]), t));
                        }
                    }
                }
            }

            if tab_idx < 4
                && let Some(ic) = extracted[tab_idx][frame_idx].as_ref()
            {
                let s_fit = (mw / ic.core_w.max(1) as f32).min(mh / ic.core_h.max(1) as f32);
                let max_target_cw = (tab_idx == 1 && bay.has_gap)
                    .then(|| inner_w.saturating_sub(6).max(2));
                composite_resampled_icon(
                    &mut rgba,
                    span_w,
                    inner_left,
                    inner_right,
                    bay.bay_h,
                    ic,
                    s_fit.min(uniform_scale),
                    center_x,
                    target_cy,
                    safe_top,
                    safe_bot,
                    curved_plan.is_some(),
                    max_target_cw,
                );
            } else {
                // Anchor's SDF extents span [-1.00, +1.03] (2.03) vs Aircraft's
                // [-0.94, +0.88] (1.82); normalize Anchor height so both match
                // their native peers' rendered pixel height 1:1.
                let sdf_icon = fallback_sdfs[tab_idx];
                let extent_norm = if matches!(sdf_icon, SdfIcon::Anchor) {
                    0.90
                } else {
                    1.0
                };
                let sdf_h = mh.min(base_sdf_h * extent_norm);
                let sdf_w = common_max_w.min(mw).min(base_sdf_h * 0.90);
                let mat = mats[frame_idx].unwrap_or_else(|| fallback_material(theme, frame_idx));
                render_sculpted_sdf_icon(
                    &mut rgba,
                    span_w,
                    inner_left,
                    inner_right,
                    bay.bay_h,
                    sdf_icon,
                    mat,
                    sdf_w,
                    sdf_h,
                    center_x,
                    target_cy,
                );
            }

            RenderedChromeEntry {
                indices: vec![0u8; (span_w * bay.bay_h) as usize],
                rgba,
                width: span_w,
                height: bay.bay_h,
            }
        })
    });

    Some(out)
}

/// Synthesize a 6-tab-compatible `side1.shp` (`SidebarPart::Middle`) frame so
/// the sculpted tab top rim directly above `tab00..03.shp` and the background
/// sockets behind the tabs match the 6 synthesized button capsules instead of
/// the original 4-tab divider notches.
///
/// Preserves the Repair/Sell buttons above the dark horizontal trough verbatim
/// (stopping whenever `tab_y` itself sits inside the trough) and never modifies
/// the bottom housing border below `tab_y + tab_h`.
pub(super) fn synthesize_middle_for_six_tabs(
    side1: &RenderedChromeEntry,
    tab_x: u32,
    tab_y: u32,
    pitch: u32,
    blank_plates: [&RenderedChromeEntry; 6],
) -> Option<RenderedChromeEntry> {
    let w = side1.width;
    let h = side1.height;
    let bay_w: u32 = blank_plates.iter().map(|p| p.width).sum();
    if w == 0
        || h == 0
        || pitch == 0
        || tab_x >= w
        || tab_y >= h
        || bay_w < 12
        || !has_valid_rgba(side1)
        || blank_plates.iter().any(|p| !has_valid_rgba(p))
    {
        return None;
    }
    let bay_end = (tab_x + bay_w).min(w);
    let actual_bay_w = bay_end.saturating_sub(tab_x);
    if actual_bay_w < 12 {
        return None;
    }

    let mut rgba = side1.rgba.clone();
    let luma_at = |buf: &[u8], x: u32, y: u32| -> f32 { luma_u8(pixel_at(buf, w, x, y)) };

    // Detect the top edge of the tab bezel directly above `tab_y` at each x
    // column inside the tab bay. Only scan upward when `tab_y` itself is part
    // of a bright button face (luma >= 40) so curved troughs that sit at `tab_y`
    // (e.g. Soviet/Yuri center below Repair/Sell) never bleed upward into Repair/Sell.
    let min_scan_y = tab_y.saturating_sub(11);
    let mut cap_top = vec![tab_y; actual_bay_w as usize];
    for dx in 0..actual_bay_w {
        let x = tab_x + dx;
        if luma_at(&rgba, x, tab_y) < 40.0 {
            continue;
        }
        let mut top = tab_y;
        let mut y = tab_y;
        while y > min_scan_y {
            let next_y = y - 1;
            if luma_at(&rgba, x, next_y) >= 40.0 {
                top = next_y;
                y = next_y;
            } else {
                break;
            }
        }
        cap_top[dx as usize] = top;
    }

    // Pull `cap_top` up across narrow dark 4-tab divider notches ONLY when both
    // immediate flanking columns actually extend above `tab_y`.
    for seam_idx in 1..=3u32 {
        let sx = seam_idx * pitch;
        if sx >= actual_bay_w {
            continue;
        }
        let l_flank = (sx.saturating_sub(4)..sx.saturating_sub(1))
            .map(|d| cap_top[d as usize])
            .min()
            .unwrap_or(tab_y);
        let r_flank = ((sx + 1)..(sx + 4).min(actual_bay_w))
            .map(|d| cap_top[d as usize])
            .min()
            .unwrap_or(tab_y);
        if l_flank < tab_y && r_flank < tab_y {
            let flank_top = l_flank.max(r_flank);
            let start = sx.saturating_sub(3);
            let end = (sx + 2).min(actual_bay_w.saturating_sub(1));
            for dx in start..=end {
                cap_top[dx as usize] = cap_top[dx as usize].min(flank_top);
            }
        }
    }

    // Check whether the upper rim (`y < tab_y`) actually contains genuine dark
    // 4-tab vertical divider notches (e.g. stone-roof dividers) rather than a
    // smooth unbroken chrome arch (Allied) or horizontal trough (Soviet/roller).
    let mut upper_seam_hits = 0u32;
    for seam_idx in 1..=3u32 {
        let sx = tab_x + seam_idx * pitch;
        if sx >= bay_end {
            continue;
        }
        let seam_dx = (sx - tab_x) as usize;
        if cap_top[seam_dx] >= tab_y {
            continue;
        }
        let lx = sx.saturating_sub(4).max(tab_x);
        let rx = (sx + 3).min(bay_end.saturating_sub(1));
        for y in cap_top[seam_dx]..tab_y {
            let fl = luma_at(&rgba, lx, y);
            let fr = luma_at(&rgba, rx, y);
            if fl < 45.0 || fr < 45.0 {
                continue;
            }
            let flank_min = fl.min(fr);
            let s0 = sx.saturating_sub(3).max(tab_x);
            let s1 = (sx + 2).min(bay_end.saturating_sub(1));
            let seam_min = (s0..=s1)
                .map(|x| luma_at(&rgba, x, y))
                .fold(f32::INFINITY, f32::min);
            if seam_min < flank_min * 0.65 && (flank_min - seam_min) >= 35.0 {
                upper_seam_hits += 1;
            }
        }
    }

    if upper_seam_hits >= 2 {
        // Sample a 1D horizontal upper-rim divider profile (`k in -3..=3`) across
        // the bright upper-rim rows around seam 1 BEFORE healing, keeping true
        // darkness down to 0.0 (so black dividers stay pitch-black, never grey).
        let sx1 = tab_x + pitch;
        let mut ratio_sum = [[0.0f32; 3]; 7];
        let mut ratio_cnt = [0u32; 7];
        if sx1 < bay_end {
            let seam1_dx = (sx1 - tab_x) as usize;
            let lx = sx1.saturating_sub(4).max(tab_x);
            let rx = (sx1 + 3).min(bay_end.saturating_sub(1));
            if rx > lx {
                let span = (rx - lx) as f32;
                for y in cap_top[seam1_dx]..tab_y {
                    let pl = pixel_at(&rgba, w, lx, y);
                    let pr = pixel_at(&rgba, w, rx, y);
                    if luma_u8(pl) < 45.0 || luma_u8(pr) < 45.0 {
                        continue;
                    }
                    for (ki, k) in (-3..=3i32).enumerate() {
                        let x_i = sx1 as i32 + k;
                        if x_i < tab_x as i32 || x_i >= bay_end as i32 {
                            continue;
                        }
                        let x = x_i as u32;
                        let t = (x as f32 - lx as f32) / span;
                        let cur = pixel_at(&rgba, w, x, y);
                        let mut valid = true;
                        let mut r = [1.0f32; 3];
                        for c in 0..3 {
                            let base = lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t);
                            if base > 15.0 {
                                r[c] = (f32::from(cur[c]) / base).clamp(0.0, 1.45);
                            } else {
                                valid = false;
                            }
                        }
                        if valid {
                            for c in 0..3 {
                                ratio_sum[ki][c] += r[c];
                            }
                            ratio_cnt[ki] += 1;
                        }
                    }
                }
            }
        }
        let mut mean_ratios = [[1.0f32; 3]; 7];
        let mut active_k = [false; 7];
        for ki in 0..7 {
            if ratio_cnt[ki] > 0 {
                let n = ratio_cnt[ki] as f32;
                for c in 0..3 {
                    mean_ratios[ki][c] = ratio_sum[ki][c] / n;
                }
                let avg = (mean_ratios[ki][0] + mean_ratios[ki][1] + mean_ratios[ki][2]) / 3.0;
                if avg < 0.80 || avg > 1.20 {
                    active_k[ki] = true;
                    // Snap near-black ratios cleanly to 0.0 so pure black lines
                    // stay pitch-black even on bright highlights.
                    if avg < 0.08 {
                        mean_ratios[ki] = [0.0, 0.0, 0.0];
                    }
                }
            }
        }

        // Pass 1: Tightly heal ONLY the actual dark 4-tab seam columns on the
        // upper rim (`y < tab_y`), never smearing across sloped peaks and never
        // touching the bottom frame below `tab_y + tab_h`.
        for seam_idx in 1..=3u32 {
            let sx = tab_x + seam_idx * pitch;
            if sx >= bay_end {
                continue;
            }
            let seam_dx = (sx - tab_x) as usize;
            if cap_top[seam_dx] >= tab_y {
                continue;
            }
            let y_from = cap_top[seam_dx].saturating_sub(1).max(min_scan_y);
            let s0 = sx.saturating_sub(3).max(tab_x);
            let s1 = (sx + 2).min(bay_end.saturating_sub(1));
            for y in y_from..tab_y {
                let fl_x = s0.saturating_sub(1).max(tab_x);
                let fr_x = (s1 + 1).min(bay_end.saturating_sub(1));
                let max_flank = luma_at(&rgba, fl_x, y).max(luma_at(&rgba, fr_x, y));
                if max_flank < 40.0 {
                    continue;
                }
                let thr = (max_flank * 0.68).max(42.0);
                let mut d0 = None;
                let mut d1 = None;
                for x in s0..=s1 {
                    if luma_at(&rgba, x, y) < thr {
                        d0.get_or_insert(x);
                        d1 = Some(x);
                    }
                }
                let (Some(first_dark), Some(last_dark)) = (d0, d1) else {
                    continue;
                };
                let lx = first_dark.saturating_sub(1).max(tab_x);
                let rx = (last_dark + 1).min(bay_end.saturating_sub(1));
                if rx <= lx + 1 {
                    continue;
                }
                let pl = pixel_at(&rgba, w, lx, y);
                let pr = pixel_at(&rgba, w, rx, y);
                let ll = luma_u8(pl);
                let lr = luma_u8(pr);
                if ll < 40.0 && lr < 40.0 {
                    continue;
                }
                let span = (rx - lx) as f32;
                for x in (lx + 1)..rx {
                    let off = ((y * w + x) * 4) as usize;
                    if ll >= 40.0 && lr >= 40.0 {
                        let t = (x - lx) as f32 / span;
                        for c in 0..4 {
                            rgba[off + c] =
                                clamp_u8(lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t));
                        }
                    } else if ll >= 40.0 {
                        rgba[off..off + 4].copy_from_slice(&pl);
                    } else {
                        rgba[off..off + 4].copy_from_slice(&pr);
                    }
                }
            }
        }

        // Pass 2: Project the sampled 1D divider profile cleanly upward across
        // EVERY row `local_cap_y .. tab_y` at all 5 new 6-tab boundaries.
        let mut div_acc = 0u32;
        for plate in blank_plates.iter().take(5) {
            div_acc += plate.width;
            if div_acc == 0 || div_acc >= actual_bay_w {
                continue;
            }
            let div_x = tab_x + div_acc;
            let local_cap_y = cap_top[div_acc as usize].min(cap_top[(div_acc - 1) as usize]);
            if local_cap_y >= tab_y {
                continue;
            }
            for y in local_cap_y..tab_y {
                for (ki, k) in (-3..=3i32).enumerate() {
                    if !active_k[ki] {
                        continue;
                    }
                    let x_i = div_x as i32 + k;
                    if x_i < tab_x as i32 || x_i >= bay_end as i32 {
                        continue;
                    }
                    let x = x_i as u32;
                    let off = ((y * w + x) * 4) as usize;
                    let cur = pixel_at(&rgba, w, x, y);
                    if cur[3] < 128 || luma_u8(cur) < 35.0 {
                        continue;
                    }
                    for c in 0..3 {
                        rgba[off + c] = clamp_u8(f32::from(cur[c]) * mean_ratios[ki][c]);
                    }
                }
            }
        }
    }

    // Pass 3: Composite the 6 synthesized blank button capsules into the tab bay
    // so the background sockets, rounded corners, and 1px chrome gaps match 1:1.
    let mut x_off = 0u32;
    for plate in &blank_plates {
        let ph = plate.height.min(h.saturating_sub(tab_y));
        for y in 0..ph {
            for x in 0..plate.width {
                let dst_x = tab_x + x_off + x;
                if dst_x >= w {
                    continue;
                }
                let p = entry_pixel(plate, x, y);
                if p[3] >= 128 {
                    let off = (((tab_y + y) * w + dst_x) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&p);
                }
            }
        }
        x_off += plate.width;
    }

    Some(RenderedChromeEntry {
        indices: side1.indices.clone(),
        rgba,
        width: w,
        height: h,
    })
}

/// Patch an overlapping `repair.shp` or `sell.shp` frame when
/// [`synthesize_middle_for_six_tabs`] modified the upper tab roof (`y < tab_y`)
/// underneath it (e.g. stone-wall sidebars where `repair.shp`/`sell.shp`
/// include the top of the 4-tab roof and draw on top of `side1.shp`).
///
/// Returns `None` when `six_side1` matches `raw_side1` across the button's
/// entire upper-rim overlap so unaffected factions pay zero atlas cost.
pub(super) fn patch_button_for_six_tabs(
    button: &RenderedChromeEntry,
    btn_x: u32,
    btn_y: u32,
    raw_side1: &RenderedChromeEntry,
    six_side1: &RenderedChromeEntry,
    tab_y: u32,
) -> Option<RenderedChromeEntry> {
    let bw = button.width;
    let bh = button.height;
    let s1_w = raw_side1.width.min(six_side1.width);
    let s1_h = raw_side1.height.min(six_side1.height);
    if bw == 0
        || bh == 0
        || btn_x >= s1_w
        || btn_y >= tab_y
        || !has_valid_rgba(button)
        || !has_valid_rgba(raw_side1)
        || !has_valid_rgba(six_side1)
    {
        return None;
    }
    let y_limit = tab_y.min(s1_h).saturating_sub(btn_y).min(bh);
    let x_limit = s1_w.saturating_sub(btn_x).min(bw);
    if y_limit == 0 || x_limit == 0 {
        return None;
    }

    // Only patch pixels where `button` echoes `raw_side1`'s upper tab roof
    // (same material within a mild idle/pressed brightness shift) so custom
    // Repair/Sell button bodies or colored icons overlapping `y < tab_y` are
    // never overwritten or slashed by realigned roof dividers.
    let matches_raw_roof = |pb: [u8; 4], pr: [u8; 4]| -> bool {
        let sat_b = rgb_sat(f32::from(pb[0]), f32::from(pb[1]), f32::from(pb[2]));
        let sat_r = rgb_sat(f32::from(pr[0]), f32::from(pr[1]), f32::from(pr[2]));
        l1_rgb(pb, pr) <= 96.0 && (sat_b - sat_r).abs() <= 35.0
    };
    let should_patch = |x: u32, y: u32| -> bool {
        let pb = entry_pixel(button, x, y);
        if pb[3] < 128 {
            return false;
        }
        let gx = btn_x + x;
        let gy = btn_y + y;
        let pr = entry_pixel(raw_side1, gx, gy);
        let ps = entry_pixel(six_side1, gx, gy);
        pr != ps && matches_raw_roof(pb, pr)
    };

    let mut any_diff = false;
    for y in 0..y_limit {
        for x in 0..x_limit {
            if should_patch(x, y) {
                any_diff = true;
                break;
            }
        }
        if any_diff {
            break;
        }
    }
    if !any_diff {
        return None;
    }

    let mut rgba = button.rgba.clone();
    for y in 0..y_limit {
        let gy = btn_y + y;
        let mut x = 0u32;
        while x < x_limit {
            if !should_patch(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < x_limit && should_patch(x, y) {
                x += 1;
            }
            let x1 = x - 1;
            let count = (x1 - x0 + 1) as f32;
            let mut raw_luma_sum = 0.0f32;
            let mut six_luma_sum = 0.0f32;
            for rx in x0..=x1 {
                raw_luma_sum += luma_u8(entry_pixel(raw_side1, btn_x + rx, gy));
                six_luma_sum += luma_u8(entry_pixel(six_side1, btn_x + rx, gy));
            }
            let mean_raw = raw_luma_sum / count;
            let mean_six = six_luma_sum / count;

            if mean_six > mean_raw + 12.0 {
                // Healed old 4-tab dark divider: interpolate from the button's
                // own flanking roof pixels so idle/pressed brightness shifts
                // match seamlessly with zero tint step.
                let lx = (1..=2u32).find_map(|d| {
                    let cx = x0.checked_sub(d)?;
                    let p = entry_pixel(button, cx, y);
                    let pr = entry_pixel(raw_side1, btn_x + cx, gy);
                    (p[3] >= 128
                        && luma_u8(p) >= 40.0
                        && pr == entry_pixel(six_side1, btn_x + cx, gy)
                        && matches_raw_roof(p, pr))
                    .then_some(cx)
                });
                let rx = (1..=2u32).find_map(|d| {
                    let cx = x1 + d;
                    if cx >= x_limit {
                        return None;
                    }
                    let p = entry_pixel(button, cx, y);
                    let pr = entry_pixel(raw_side1, btn_x + cx, gy);
                    (p[3] >= 128
                        && luma_u8(p) >= 40.0
                        && pr == entry_pixel(six_side1, btn_x + cx, gy)
                        && matches_raw_roof(p, pr))
                    .then_some(cx)
                });
                for cx in x0..=x1 {
                    let off = ((y * bw + cx) * 4) as usize;
                    match (lx, rx) {
                        (Some(l), Some(r)) if r > l => {
                            let pl = entry_pixel(button, l, y);
                            let pr = entry_pixel(button, r, y);
                            let t = (cx - l) as f32 / (r - l) as f32;
                            for c in 0..3 {
                                rgba[off + c] =
                                    clamp_u8(lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t));
                            }
                            rgba[off + 3] = 255;
                        }
                        (Some(f), None) | (None, Some(f)) => {
                            rgba[off..off + 4].copy_from_slice(&entry_pixel(button, f, y));
                        }
                        _ => {
                            rgba[off..off + 4]
                                .copy_from_slice(&entry_pixel(six_side1, btn_x + cx, gy));
                        }
                    }
                }
            } else if mean_six < mean_raw - 12.0 {
                // Newly carved 6-tab divider: apply the exact darkness ratio
                // onto the button's own pixel (snapping pure black cleanly).
                for cx in x0..=x1 {
                    let off = ((y * bw + cx) * 4) as usize;
                    let ps = entry_pixel(six_side1, btn_x + cx, gy);
                    let pr = entry_pixel(raw_side1, btn_x + cx, gy);
                    if luma_u8(ps) < 8.0 {
                        rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 255]);
                    } else {
                        let pb = entry_pixel(button, cx, y);
                        for c in 0..3 {
                            rgba[off + c] = if pr[c] > 12 {
                                let ratio = (f32::from(ps[c]) / f32::from(pr[c])).clamp(0.0, 1.45);
                                clamp_u8(f32::from(pb[c]) * ratio)
                            } else {
                                ps[c]
                            };
                        }
                        rgba[off + 3] = pb[3];
                    }
                }
            } else {
                for cx in x0..=x1 {
                    let off = ((y * bw + cx) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&entry_pixel(six_side1, btn_x + cx, gy));
                }
            }
        }
    }

    Some(RenderedChromeEntry {
        indices: button.indices.clone(),
        rgba,
        width: bw,
        height: bh,
    })
}

#[cfg(all(test, tests_render_s_z))]
#[path = "sidebar_chrome_six_tabs_tests.rs"]
mod tests;
