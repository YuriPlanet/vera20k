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
    br_plate_bright: bool,
    br_rim: [f32; 3],
}

/// Extracted artist icon bitmap plus its core (unpadded) visual dimensions.
struct ExtractedIcon {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    core_w: u32,
    core_h: u32,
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

/// Stitch the 4 native blank tab frames at native pitch and smoothly heal the
/// 3 old 4-tab divider seams to recover the continuous outer arch envelope.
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

    let heal_half: u32 = if pitch <= 29 { 5 } else { 4 };
    for seam_idx in 1..=3u32 {
        let sx = seam_idx * pitch;
        let lx = sx.saturating_sub(heal_half);
        let rx = (sx + heal_half).min(bay_w.saturating_sub(1));
        if rx <= lx + 1 {
            continue;
        }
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
        let mut found_bot = h.saturating_sub(1);
        for y in start_y..h {
            let p = pixel_at(rgba, w, x, y);
            if p[3] < 128 || luma_u8(p) < 24.0 {
                found_bot = y.saturating_sub(1).max(start_y);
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

    // Extract native 1px chrome divider column from `side1` when `pitch > tab_w` (Allied).
    let gap_col: Option<(Vec<u8>, f32, f32)> = if has_gap {
        side1.and_then(|(s1, tab_x, tab_y)| {
            let gx = tab_x + tab_w;
            if gx >= s1.width || tab_y + bay_h > s1.height {
                return None;
            }
            let mut col_rgba = vec![0u8; (bay_h * 4) as usize];
            for y in 0..bay_h {
                let p = entry_pixel(s1, gx, tab_y + y);
                let off = (y * 4) as usize;
                col_rgba[off..off + 4].copy_from_slice(&p);
            }
            let gap_top = 0.5
                * (t_tops[0].last().copied().unwrap_or(0.0)
                    + t_tops[1].first().copied().unwrap_or(0.0));
            let gap_bot = 0.5
                * (t_bots[0].last().copied().unwrap_or(bay_h as f32 - 1.0)
                    + t_bots[1].first().copied().unwrap_or(bay_h as f32 - 1.0));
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
                } else if x < edge_px {
                    x as f32
                } else if x >= btn_w.saturating_sub(edge_px) {
                    dw.saturating_sub(btn_w - x) as f32
                } else {
                    let mid_dst = btn_w.saturating_sub(2 * edge_px).max(1) as f32;
                    let mid_src = dw.saturating_sub(2 * edge_px).max(1) as f32;
                    edge_px as f32 + ((x - edge_px) as f32 + 0.5) / mid_dst * mid_src - 0.5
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
    let mut interior = vec![false; w * h];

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

            if opaque && y >= 2 && y + 2 < h && x >= 3 && x + 3 < w {
                interior[idx] = true;
                sat0_interior.push(s0);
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
    if plate_sat < 30.0 && sat0_p85 > 90.0 && plate_change_01 >= 18.0 {
        let raw_gold: Vec<bool> = (0..w * h)
            .map(|i| interior[i] && sat0[i] > 65.0 && d02[i] >= 55.0)
            .collect();
        let gold = largest_central_components(&raw_gold, w, h);
        let gold_dil = dilate1(&gold, w, h);
        let core: Vec<bool> = (0..w * h)
            .map(|i| gold[i] || (gold_dil[i] && interior[i] && lum0[i] > 215.0 && d02[i] >= 65.0))
            .collect();
        let core_dil = dilate1(&core, w, h);
        let mask: Vec<bool> = (0..w * h)
            .map(|i| {
                core[i]
                    || (core_dil[i]
                        && interior[i]
                        && (sat0[i] > 45.0 || lum0[i] > 205.0)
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
            let tb = (b * xf.gain[2] + xf.bias[2]).clamp(0.0, 255.0);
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

    let core_w = (max_cx - min_cx + 1) as u32;
    let core_h = (max_cy - min_cy + 1) as u32;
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

    Some(ExtractedIcon {
        rgba,
        width: cw,
        height: ch,
        core_w,
        core_h,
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

fn resample_premultiplied_lanczos2(src_rgba: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Vec<u8> {
    if sw == tw && sh == th {
        return src_rgba.to_vec();
    }
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let tw_u = tw as usize;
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

    let sx = sw as f32 / tw.max(1) as f32;
    let sy = sh as f32 / th.max(1) as f32;
    let rad_x = 2.0 * sx.max(1.0);
    let rad_y = 2.0 * sy.max(1.0);
    let inv_sx = 1.0 / sx.max(1.0);
    let inv_sy = 1.0 / sy.max(1.0);

    // Horizontal pass.
    let mut tmp = vec![[0.0f32; 4]; sh_u * tw_u];
    for dx in 0..tw_u {
        let cx = (dx as f32 + 0.5) * sx - 0.5;
        let x0 = (cx - rad_x).floor().max(0.0) as usize;
        let x1 = ((cx + rad_x).ceil() as usize).min(sw_u.saturating_sub(1));
        for y in 0..sh_u {
            let mut acc = [0.0f32; 4];
            let mut wsum = 0.0f32;
            for ix in x0..=x1 {
                let w = lanczos2((ix as f32 - cx) * inv_sx);
                if w != 0.0 {
                    let p = pm[y * sw_u + ix];
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                    acc[2] += p[2] * w;
                    acc[3] += p[3] * w;
                    wsum += w;
                }
            }
            if wsum > 1e-6 {
                tmp[y * tw_u + dx] = [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum, acc[3] / wsum];
            }
        }
    }

    // Vertical pass.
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
                if a > 0.01 {
                    out[off] = clamp_u8(acc[0] / wsum / a);
                    out[off + 1] = clamp_u8(acc[1] / wsum / a);
                    out[off + 2] = clamp_u8(acc[2] / wsum / a);
                    out[off + 3] = clamp_u8((a * 255.0 - 10.0) * 1.14);
                }
            }
        }
    }
    out
}

fn composite_resampled_icon(
    dst: &mut [u8],
    dst_w: u32,
    btn_w: u32,
    dst_h: u32,
    icon: &ExtractedIcon,
    scale: f32,
    nudge_x: i32,
    nudge_y: i32,
    local_top: i32,
    local_bot: i32,
) {
    let tw = ((icon.width as f32 * scale).round() as u32)
        .max(1)
        .min(btn_w.saturating_sub(2).max(1));
    let th = ((icon.height as f32 * scale).round() as u32)
        .max(1)
        .min(dst_h.saturating_sub(4).max(1));
    let resampled = resample_premultiplied_lanczos2(&icon.rgba, icon.width, icon.height, tw, th);

    let ox = (btn_w as i32 - tw as i32) / 2 + nudge_x;
    let mut oy = (dst_h as i32 - th as i32) / 2 + nudge_y;
    if oy + th as i32 > local_bot + 1 {
        oy = (local_bot + 1 - th as i32).max(local_top);
    }
    if oy < local_top {
        oy = local_top;
    }

    for ty in 0..th {
        let dy = oy + ty as i32;
        if dy < 0 || dy >= dst_h as i32 {
            continue;
        }
        for tx in 0..tw {
            let dx = ox + tx as i32;
            if dx < 0 || dx >= btn_w as i32 {
                continue;
            }
            let src_off = ((ty * tw + tx) * 4) as usize;
            let sa = f32::from(resampled[src_off + 3]) / 255.0;
            if sa <= 0.01 {
                continue;
            }
            let dst_off = ((dy as u32 * dst_w + dx as u32) * 4) as usize;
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
    let (im, used_frames) = if let Some(mask) = icon_masks[1].as_ref() {
        (mask, native_tabs[1])
    } else if let Some(mask) = icon_masks[0].as_ref() {
        (mask, native_tabs[0])
    } else {
        return None;
    };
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

    // Sample bottom-right exterior rim & top-left interior edge.
    let mut br_pts: Vec<[f32; 3]> = Vec::new();
    let mut br_delta_sum = 0.0f32;
    let mut br_delta_count = 0u32;
    let mut tl_in_max_luma = 0.0f32;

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
                    tl_in_max_luma = tl_in_max_luma.max(luma_u8(ps));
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

    let tl_white_rim = !debossed && !hologram && tl_in_max_luma > 235.0 && br_delta_mean <= 5.0;

    Some(IconMaterial {
        hi: col_hi,
        mid: col_mid,
        lo: col_lo,
        debossed,
        hologram,
        warm_gold_bevel,
        tl_white_rim,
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
    btn_w: u32,
    dst_h: u32,
    icon: SdfIcon,
    mat: IconMaterial,
    box_w: f32,
    box_h: f32,
    nudge_x: i32,
    nudge_y: i32,
) {
    let cx = (btn_w as f32 - 1.0) * 0.5 + nudge_x as f32;
    let cy = (dst_h as f32 - 1.0) * 0.5 + nudge_y as f32;
    let rx = (box_w * 0.5).max(1.0);
    let ry = (box_h * 0.5).max(1.0);
    let px_scale = 0.5 * (rx + ry);
    let offsets = [-0.375f32, -0.125, 0.125, 0.375];

    for y in 0..dst_h {
        let ny0 = (y as f32 - cy) / ry;
        for x in 0..btn_w {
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
            let cov = hits as f32 / 16.0;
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
                let halo = (1.0 - out_px / 1.35).clamp(0.0, 1.0) * (1.0 - cov) * 0.38;
                pr *= 1.0 - halo;
                pg *= 1.0 - halo;
                pb *= 1.0 - halo;

                let contour = (1.0 - (-d0 / 0.24)).clamp(0.0, 1.0);
                let ic = [
                    lerp_f32(mat.lo[0] * 0.60, mat.hi[0], contour),
                    lerp_f32(mat.lo[1] * 0.60, mat.hi[1], contour),
                    lerp_f32(mat.lo[2] * 0.60, mat.hi[2], contour),
                ];
                let eff_a = cov * (0.64 + 0.36 * contour);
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
                if mat.br_plate_bright {
                    let dim = 1.0 - tl_outer * 0.52;
                    pr = (pr * dim + br_outer * 68.0).clamp(0.0, 255.0);
                    pg = (pg * dim + br_outer * 68.0).clamp(0.0, 255.0);
                    pb = (pb * dim + br_outer * 68.0).clamp(0.0, 255.0);
                } else {
                    let dim = 1.0 - br_outer * 0.58;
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
    if blanks.iter().any(|b| b.width < 8 || b.height < 8) {
        return None;
    }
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
    let extracted: [[Option<ExtractedIcon>; 5]; 4] = std::array::from_fn(|t| {
        std::array::from_fn(|f| {
            if f == 2 {
                None
            } else {
                icon_masks[t]
                    .as_ref()
                    .and_then(|im| extract_native_icon(native_tabs[t], im, f))
            }
        })
    });

    // Compute one unified optical scale across tabs 0..4 so narrow tall icons
    // (Infantry) stay balanced with Building, Defense and Vehicles.
    let inner_btn_w = if bay.has_gap {
        bay.spans[1].1.saturating_sub(1).max(1)
    } else {
        bay.spans[1].1.max(1)
    };
    let target_max_w = inner_btn_w
        .saturating_sub(if bay.has_gap { 4 } else { 5 })
        .max(11) as f32;
    let target_max_h = if bay.has_gap { 15.0f32 } else { 16.5f32 };
    let scale_cap = if bay.has_gap { 0.80f32 } else { 0.84f32 };

    let mut nat_scales: Vec<f32> = Vec::with_capacity(4);
    for tab in &extracted {
        if let Some(ic) = tab[0].as_ref()
            && ic.core_w > 0
            && ic.core_h > 0
        {
            nat_scales.push((target_max_w / ic.core_w as f32).min(target_max_h / ic.core_h as f32));
        }
    }
    let ref_scale = if nat_scales.is_empty() {
        scale_cap
    } else {
        median_f32(&mut nat_scales).min(scale_cap)
    };

    // Measure median rendered height of extracted tabs 0..4 so Aircraft & Anchor
    // automatically match each side/mod's optical icon height.
    let mut rendered_heights: Vec<f32> = Vec::with_capacity(4);
    for (idx, tab) in extracted.iter().enumerate() {
        if let Some(ic) = tab[0].as_ref() {
            let outer_shrink = if idx == 0 && bay.has_gap { 1.0 } else { 0.0 };
            let mw = (target_max_w - outer_shrink).max(11.0);
            let mh = (target_max_h - outer_shrink).max(12.0);
            let s_fit = (mw / ic.core_w.max(1) as f32).min(mh / ic.core_h.max(1) as f32);
            let s_cap = if (ic.core_h as f32) > (ic.core_w as f32) * 1.15 {
                ref_scale
            } else {
                (ref_scale * 1.06).min(scale_cap)
            };
            rendered_heights.push(ic.core_h as f32 * s_fit.min(s_cap));
        }
    }
    let base_sdf_h = if rendered_heights.is_empty() {
        if bay.has_gap { 14.5 } else { 16.0 }
    } else {
        let med_h = median_f32(&mut rendered_heights);
        if bay.has_gap {
            med_h.clamp(13.8, 15.0)
        } else {
            med_h.clamp(14.5, 16.0)
        }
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
        let btn_w = if bay.has_gap && tab_idx < 5 {
            span_w.saturating_sub(1).max(1)
        } else {
            span_w
        };
        let p2 = &bay.plates[tab_idx];
        let mid_gx = (x0 + btn_w / 2).min(bay.env_top.len().saturating_sub(1) as u32) as usize;
        let (nudge_y, local_top, local_bot) = if bay.flat_bay {
            (0i32, 3i32, bay.bay_h as i32 - 4)
        } else {
            let local_cy = 0.5 * (bay.env_top[mid_gx] + bay.env_bot[mid_gx]);
            let ny = (local_cy - (bay.bay_h as f32 - 1.0) * 0.5).round() as i32;
            (
                ny,
                bay.env_top[mid_gx].round() as i32 + 1,
                bay.env_bot[mid_gx].round() as i32 - 1,
            )
        };

        let outer_shrink = if matches!(tab_idx, 0 | 5) && bay.has_gap {
            1.0f32
        } else {
            0.0f32
        };
        let mw =
            (btn_w.saturating_sub(if bay.has_gap { 4 } else { 5 }) as f32 - outer_shrink).max(11.0);
        let mh =
            (target_max_h.min((local_bot - local_top).max(12) as f32) - outer_shrink).max(12.0);
        let nx = match tab_idx {
            0 => 1,
            5 => -1,
            _ => 0,
        };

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

            if tab_idx < 4
                && let Some(ic) = extracted[tab_idx][frame_idx].as_ref()
            {
                let ny = nudge_y + i32::from(tab_idx == 0 && bay.has_gap);
                let s_fit = (mw / ic.core_w.max(1) as f32).min(mh / ic.core_h.max(1) as f32);
                let s_cap = if (ic.core_h as f32) > (ic.core_w as f32) * 1.15 {
                    ref_scale
                } else {
                    (ref_scale * 1.06).min(scale_cap)
                };
                composite_resampled_icon(
                    &mut rgba,
                    span_w,
                    btn_w,
                    bay.bay_h,
                    ic,
                    s_fit.min(s_cap),
                    nx,
                    ny,
                    local_top,
                    local_bot,
                );
            } else {
                let sdf_h = mh.min(
                    base_sdf_h
                        - if tab_idx == 5 && bay.has_gap {
                            0.6
                        } else {
                            0.0
                        },
                );
                let sdf_w = mw.min(sdf_h * 0.92);
                let ny = nudge_y + i32::from(matches!(tab_idx, 0 | 5) && bay.has_gap);
                let mat = mats[frame_idx].unwrap_or_else(|| fallback_material(theme, frame_idx));
                render_sculpted_sdf_icon(
                    &mut rgba,
                    span_w,
                    btn_w,
                    bay.bay_h,
                    fallback_sdfs[tab_idx],
                    mat,
                    sdf_w,
                    sdf_h,
                    nx,
                    ny,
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
/// by scanning upward from `tab_y` per column only across bright rim pixels.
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
    if w == 0 || h == 0 || tab_x >= w || tab_y >= h || bay_w < 12 {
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
    // column inside the tab bay, stopping at the dark horizontal trough below
    // Repair/Sell so those buttons and their center seam stay untouched.
    let min_scan_y = tab_y.saturating_sub(11);
    let mut cap_top = vec![tab_y; actual_bay_w as usize];
    for dx in 0..actual_bay_w {
        let x = tab_x + dx;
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

    // Pull `cap_top` up across the 3 old 4-tab dark divider notches before healing.
    let heal_half: u32 = 4;
    for seam_idx in 1..=3u32 {
        let sx = seam_idx * pitch;
        if sx >= actual_bay_w {
            continue;
        }
        let lx = sx.saturating_sub(heal_half + 2);
        let rx = (sx + heal_half + 1).min(actual_bay_w.saturating_sub(1));
        let flank_top = cap_top[lx as usize].min(cap_top[rx as usize]);
        let start = sx.saturating_sub(heal_half + 1);
        let end = (sx + heal_half).min(actual_bay_w.saturating_sub(1));
        for dx in start..=end {
            cap_top[dx as usize] = cap_top[dx as usize].min(flank_top);
        }
    }

    // Sample the native upper-rim divider modulation around seam 1 before healing
    // so the 5 new boundaries replicate the exact native bezel notch shading.
    let sx1 = tab_x + pitch;
    let mut seam_rel_rows: Vec<(i32, [[f32; 3]; 7])> = Vec::new();
    if sx1 < bay_end {
        for dy in -8..=0i32 {
            let y_i = tab_y as i32 + dy;
            if y_i < min_scan_y as i32 || y_i >= h as i32 {
                continue;
            }
            let y = y_i as u32;
            let lx = sx1.saturating_sub(5).max(tab_x);
            let rx = (sx1 + 4).min(bay_end.saturating_sub(1));
            if rx <= lx {
                continue;
            }
            let pl = pixel_at(&rgba, w, lx, y);
            let pr = pixel_at(&rgba, w, rx, y);
            if luma_u8(pl) < 38.0 && luma_u8(pr) < 38.0 {
                continue;
            }
            let mut ratios = [[1.0f32; 3]; 7];
            let span = (rx - lx) as f32;
            for (ki, k) in (-3..=3i32).enumerate() {
                let x_i = sx1 as i32 + k;
                if x_i < tab_x as i32 || x_i >= bay_end as i32 {
                    continue;
                }
                let x = x_i as u32;
                let t = (x as f32 - lx as f32) / span;
                let cur = pixel_at(&rgba, w, x, y);
                for c in 0..3 {
                    let base = lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t);
                    ratios[ki][c] = if base > 15.0 {
                        (f32::from(cur[c]) / base).clamp(0.12, 1.45)
                    } else {
                        1.0
                    };
                }
            }
            seam_rel_rows.push((dy, ratios));
        }
    }

    // Pass 1: Heal the 3 old 4-tab vertical divider seams across the top rim & bay.
    for seam_idx in 1..=3u32 {
        let sx = tab_x + seam_idx * pitch;
        if sx >= bay_end {
            continue;
        }
        let lx = sx.saturating_sub(heal_half + 1).max(tab_x);
        let rx = (sx + heal_half).min(bay_end.saturating_sub(1));
        if rx <= lx + 1 {
            continue;
        }
        let seam_dx = (sx - tab_x) as usize;
        let y_from = cap_top[seam_dx].saturating_sub(1).max(min_scan_y);
        let span = (rx - lx) as f32;
        for y in y_from..h {
            if y < tab_y && luma_at(&rgba, lx, y) < 40.0 && luma_at(&rgba, rx, y) < 40.0 {
                continue;
            }
            let pl = pixel_at(&rgba, w, lx, y);
            let pr = pixel_at(&rgba, w, rx, y);
            if pl[3] < 64 && pr[3] < 64 {
                continue;
            }
            for x in (lx + 1)..rx {
                let t = (x - lx) as f32 / span;
                let off = ((y * w + x) * 4) as usize;
                for c in 0..4 {
                    rgba[off + c] = clamp_u8(lerp_f32(f32::from(pl[c]), f32::from(pr[c]), t));
                }
            }
        }
    }

    // Pass 2: Project the sampled native upper-rim notch shading onto the 5 new boundaries.
    let base_cap_y = cap_top[pitch.min(actual_bay_w.saturating_sub(1)) as usize] as i32;
    let mut div_acc = 0u32;
    for plate in blank_plates.iter().take(5) {
        div_acc += plate.width;
        if div_acc == 0 || div_acc >= actual_bay_w {
            continue;
        }
        let div_x = tab_x + div_acc;
        let local_cap_y = cap_top[div_acc as usize].min(cap_top[(div_acc - 1) as usize]) as i32;
        let cap_shift = local_cap_y - base_cap_y;
        for &(dy, ref ratios) in &seam_rel_rows {
            let y_i = tab_y as i32 + dy + cap_shift;
            if y_i < local_cap_y || y_i >= tab_y as i32 {
                continue;
            }
            let y = y_i as u32;
            for (ki, k) in (-3..=3i32).enumerate() {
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
                    rgba[off + c] = clamp_u8(f32::from(cur[c]) * ratios[ki][c]);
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

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn solid_entry(w: u32, h: u32, rgba: [u8; 4]) -> RenderedChromeEntry {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for px in buf.as_chunks_mut::<4>().0 {
            *px = rgba;
        }
        RenderedChromeEntry {
            indices: vec![0u8; (w * h) as usize],
            rgba: buf,
            width: w,
            height: h,
        }
    }

    fn clone_entry(entry: &RenderedChromeEntry) -> RenderedChromeEntry {
        RenderedChromeEntry {
            indices: entry.indices.clone(),
            rgba: entry.rgba.clone(),
            width: entry.width,
            height: entry.height,
        }
    }

    fn set_px(entry: &mut RenderedChromeEntry, x: u32, y: u32, c: [u8; 4]) {
        let off = ((y * entry.width + x) * 4) as usize;
        entry.rgba[off..off + 4].copy_from_slice(&c);
    }

    /// Build a synthetic Soviet-like brushed silver tab with a deep ruby-red idle
    /// emblem surrounded by bright silver bevel pixels and a molten-gold active emblem.
    fn silver_tab_with_red_gold_emblem(
        w: u32,
        h: u32,
        ix0: u32,
        ix1: u32,
        iy0: u32,
        iy1: u32,
    ) -> Vec<Option<RenderedChromeEntry>> {
        let blank = solid_entry(w, h, [175, 178, 185, 255]);
        let mut idle = clone_entry(&blank);
        let mut active = clone_entry(&blank);
        // Stamp bright silver rim around the emblem (the pixel class that tricked the old luma sort).
        for y in iy0.saturating_sub(1)..=(iy1 + 1).min(h - 1) {
            for x in ix0.saturating_sub(1)..=(ix1 + 1).min(w - 1) {
                set_px(&mut idle, x, y, [242, 244, 250, 255]);
                set_px(&mut active, x, y, [242, 244, 250, 255]);
            }
        }
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                set_px(&mut idle, x, y, [216, 12, 16, 255]);
                set_px(&mut active, x, y, [252, 224, 24, 255]);
            }
        }
        vec![Some(idle), Some(active), Some(blank)]
    }

    #[test]
    fn six_tab_spans_fit_allied_and_soviet_bays_exactly() {
        let allied = six_tab_spans(115);
        assert_eq!(allied.map(|(_, w)| w), [20, 19, 19, 19, 19, 19]);
        assert_eq!(allied[5].0 + allied[5].1, 115);

        let soviet = six_tab_spans(128);
        assert_eq!(soviet.map(|(_, w)| w), [22, 21, 21, 21, 21, 22]);
        assert_eq!(soviet[5].0 + soviet[5].1, 128);
    }

    #[test]
    fn synthesize_builds_six_by_five_frames_with_anchor_icon_for_all_themes() {
        for (theme, pitch, tab_w, tab_h) in [
            (SidebarTheme::Allied, 29, 28, 27),
            (SidebarTheme::Soviet, 32, 32, 28),
            (SidebarTheme::Yuri, 32, 32, 28),
        ] {
            let frames = vec![
                Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
                Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
                Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
            ];
            let synth = synthesize(theme, pitch, [&frames, &frames, &frames, &frames], None)
                .expect("6-tab chrome should synthesize");
            let total_w: u32 = synth.iter().map(|tab| tab[0].width).sum();
            assert_eq!(total_w, pitch * 3 + tab_w);
            // Idle (frame 0) and Active (frame 1) must differ from blank (frame 2) on Naval Anchor tab.
            assert_ne!(synth[5][0].rgba, synth[5][2].rgba);
            assert_ne!(synth[5][1].rgba, synth[5][0].rgba);
        }
    }

    #[test]
    fn synthesize_preserves_saturated_red_idle_icon_on_bright_silver_plate() {
        let frames = silver_tab_with_red_gold_emblem(32, 28, 8, 23, 6, 21);
        let synth = synthesize(
            SidebarTheme::Soviet,
            32,
            [&frames, &frames, &frames, &frames],
            None,
        )
        .expect("Soviet 6-tab chrome should synthesize");

        // Regression check: Aircraft (tab 4) & Anchor (tab 5) idle frames must sample
        // true ruby-red body color, not bright grey bevel pixels, and keep the silver plate untinted.
        for tab_idx in [4usize, 5usize] {
            let idle = &synth[tab_idx][0];
            let red_px = (0..idle.height)
                .flat_map(|y| (0..idle.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let p = entry_pixel(idle, x, y);
                    i32::from(p[0]) - i32::from(p[1]) > 100
                        && i32::from(p[0]) - i32::from(p[2]) > 100
                })
                .count();
            assert!(
                red_px >= 20,
                "tab {tab_idx} idle icon must be saturated red (got only {red_px} red px)"
            );
        }

        // Active silver plate must not wash out when stock art keeps the plate unchanged.
        let corner_blank = entry_pixel(&synth[4][2], 2, 2);
        let corner_active = entry_pixel(&synth[4][1], 2, 2);
        assert_eq!(corner_active, corner_blank);
    }

    #[test]
    fn synthesize_scales_narrow_tall_infantry_proportionally_to_peers() {
        let wide_icon = silver_tab_with_red_gold_emblem(32, 28, 6, 25, 4, 23); // 20x20
        let tall_narrow = silver_tab_with_red_gold_emblem(32, 28, 10, 21, 3, 24); // 12x22
        let synth = synthesize(
            SidebarTheme::Soviet,
            32,
            [&wide_icon, &wide_icon, &tall_narrow, &wide_icon],
            None,
        )
        .expect("6-tab chrome should synthesize");

        let red_height = |entry: &RenderedChromeEntry| -> u32 {
            let mut min_y = entry.height;
            let mut max_y = 0u32;
            for y in 0..entry.height {
                for x in 0..entry.width {
                    let p = entry_pixel(entry, x, y);
                    if i32::from(p[0]) - i32::from(p[1]) > 80 {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            max_y.saturating_sub(min_y) + 1
        };

        let h_def = red_height(&synth[1][0]);
        let h_inf = red_height(&synth[2][0]);
        assert!(
            h_inf <= h_def + 2,
            "narrow tall Infantry icon ({h_inf}px) must not loom taller than Defense ({h_def}px)"
        );
    }

    #[test]
    fn synthesize_leaves_neutral_chrome_untinted_on_allied_active_tab() {
        // Allied-like 28x27 tab: neutral silver corner at top-right, bright blue glass body,
        // active frame brightens the blue glass to cyan while keeping the silver corner neutral.
        let mut blank = solid_entry(28, 27, [48, 126, 224, 255]);
        let mut idle = clone_entry(&blank);
        let mut active = solid_entry(28, 27, [120, 192, 218, 255]);
        for y in 0..4 {
            for x in 24..28 {
                let silver = [196, 198, 202, 255];
                set_px(&mut blank, x, y, silver);
                set_px(&mut idle, x, y, silver);
                set_px(&mut active, x, y, silver);
            }
        }
        for y in 6..21 {
            for x in 6..21 {
                set_px(&mut idle, x, y, [10, 42, 170, 255]);
                set_px(&mut active, x, y, [16, 108, 224, 255]);
            }
        }
        let frames = vec![Some(idle), Some(active), Some(blank)];
        let synth = synthesize(
            SidebarTheme::Allied,
            29,
            [&frames, &frames, &frames, &frames],
            None,
        )
        .expect("Allied 6-tab chrome should synthesize");

        // Tab 5's top-right outer corner (silver housing) must remain neutral grey when active.
        let corner = entry_pixel(&synth[5][1], synth[5][1].width - 2, 1);
        let chroma =
            corner[0].max(corner[1]).max(corner[2]) - corner[0].min(corner[1]).min(corner[2]);
        assert!(
            chroma <= 12,
            "silver chrome corner must stay neutral on active Allied tab, got {corner:?}"
        );
    }

    #[test]
    fn synthesize_middle_heals_four_tab_top_notches_and_draws_six_tab_dividers() {
        let w = 168u32;
        let h = 69u32;
        let tab_x = 20u32;
        let tab_y = 39u32;
        let pitch = 32u32;
        let bay_w = 128u32;

        let mut side1 = solid_entry(w, h, [160, 165, 170, 255]);
        for y in 0..h {
            for x in 0..w {
                let c = if y < 31 {
                    if x == 84 {
                        [12, 12, 12, 255]
                    } else {
                        [150, 150, 150, 255]
                    }
                } else if y < 34 {
                    [16, 16, 16, 255]
                } else {
                    [160, 165, 170, 255]
                };
                set_px(&mut side1, x, y, c);
            }
        }
        // Stamp the 3 old 4-tab dark vertical divider notches across Y=34..69.
        for seam in 1..=3u32 {
            let sx = tab_x + seam * pitch;
            for y in 34..h {
                set_px(&mut side1, sx, y, [24, 24, 24, 255]);
            }
        }

        // Build 6 distinct blank capsules with dark right-edge divider seams.
        let spans = six_tab_spans(bay_w);
        let blanks: [RenderedChromeEntry; 6] = std::array::from_fn(|i| {
            let (_, sw) = spans[i];
            let mut p = solid_entry(sw, 28, [160, 165, 170, 255]);
            if i < 5 {
                for y in 0..28 {
                    set_px(&mut p, sw - 1, y, [24, 24, 24, 255]);
                }
            }
            p
        });
        let blank_refs: [&RenderedChromeEntry; 6] = std::array::from_fn(|i| &blanks[i]);

        let patched = synthesize_middle_for_six_tabs(&side1, tab_x, tab_y, pitch, blank_refs)
            .expect("side1 should synthesize for 6-tab mode");

        // 1. Repair/Sell center seam above the dark trough must remain untouched.
        assert_eq!(entry_pixel(&patched, 84, 20), [12, 12, 12, 255]);

        // 2. Old 4-tab divider notch at tab_x + 32 (= 52) on the upper rim (Y=36) must be healed.
        let healed = entry_pixel(&patched, tab_x + pitch, 36);
        assert!(
            healed[0] > 100 && healed[1] > 100,
            "old 4-tab seam at x={} must be healed, got {:?}",
            tab_x + pitch,
            healed
        );

        // 3. All 5 new 6-tab divider seams must appear on both the upper rim (Y=36) and sockets (Y=50).
        for span in spans.iter().take(5) {
            let div_x = tab_x + span.0 + span.1;
            let rim_dark = entry_pixel(&patched, div_x, 36);
            assert!(
                rim_dark[0] < 60 && rim_dark[1] < 60 && rim_dark[2] < 60,
                "new 6-tab rim notch expected at x={}, got {:?}",
                div_x,
                rim_dark
            );
            let socket_dark = entry_pixel(&patched, div_x - 1, 50);
            assert!(
                socket_dark[0] < 50 && socket_dark[1] < 50 && socket_dark[2] < 50,
                "new 6-tab socket seam expected at x={}, got {:?}",
                div_x - 1,
                socket_dark
            );
        }
    }

    #[test]
    fn synthesize_refuses_degenerate_or_tiny_blank_frames() {
        for (w, h) in [(0u32, 0u32), (0, 28), (32, 0), (4, 4), (7, 28)] {
            let tiny = vec![Some(solid_entry(w, h, [80, 90, 100, 255]))];
            let valid = vec![Some(solid_entry(32, 28, [80, 90, 100, 255]))];
            assert!(
                synthesize(
                    SidebarTheme::Soviet,
                    32,
                    [&valid, &tiny, &valid, &valid],
                    None,
                )
                .is_none(),
                "degenerate {w}x{h} tab frame must return None without panicking"
            );
        }
    }
}
