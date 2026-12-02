//! Synthesizes the 6-tab single-row sidebar buttons (`[6][5]`: 6 tabs × 5 SHP
//! button states) directly from each faction's loaded `tab00..03.shp` frames.
//!
//! Algorithm:
//! 1. Stitch `tab00..03` frame 2 (blank) across the native tab bay width,
//!    preserving the exact outer arch and silhouette of every faction/mod.
//! 2. Interpolate across the 3 original 4-tab vertical divider seams while
//!    keeping each pixel's alpha mask intact.
//! 3. Sample the faction's real idle/active icon colors and active-plate
//!    brightening from `tab00` frames 0, 1, 2 (falling back to theme presets
//!    for synthetic/blank test shapes).
//! 4. Slice the continuous bay into 6 single-row buttons (outer arch edges
//!    receiving remainder pixels first), draw crisp native divider bevels, and
//!    stamp the 6 icons: Building, Defense, Infantry, Vehicle, Aircraft, Anchor.

use super::{RenderedChromeEntry, SidebarChromeEntry, SidebarTheme};
use crate::ui::sidebar::six_tab_spans;

/// Six-tab button sprite matrix: `[tab_index (0..6)][frame (0..5)]`.
/// Frame convention matches `ShapeButtonClass::Draw`:
/// 0 = idle, 1 = active/selected, 2 = disabled (blank), 3 = flash-idle, 4 = flash-active.
pub(crate) type SixTabArt = [[Option<SidebarChromeEntry>; 5]; 6];

const BUILDING_MASK: &[&str] = &[
    "......XXX......",
    ".....XXXXX.....",
    "....XXXXXXX....",
    "...XXXXXXXXX...",
    "..XXXXXXXXXXX..",
    ".XXXXXXXXXXXXX.",
    "XXXXXXXXXXXXXXX",
    "...............",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
];

const DEFENSE_MASK: &[&str] = &[
    "XXXXXXXXXXXXXXX",
    "XXXXXXXXXXXXXXX",
    "XXXXXXXXXXXXXXX",
    "XXXXXXXXXXXXXXX",
    "XXXXXXXXXXXXXXX",
    ".XXXXXXXXXXXXX.",
    ".XXXXXXXXXXXXX.",
    "..XXXXXXXXXXX..",
    "..XXXXXXXXXXX..",
    "...XXXXXXXXX...",
    "....XXXXXXX....",
    ".....XXXXX.....",
    "......XXX......",
    ".......X.......",
];

const INFANTRY_MASK: &[&str] = &[
    ".....XXXXX.....",
    ".....XXXXX.....",
    ".....XXXXX.....",
    "......XXX......",
    "...............",
    "..XXXXXXXXXXX..",
    ".XXXXXXXXXXXXX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    "....XXX.XXX....",
    "....XXX.XXX....",
    "....XXX.XXX....",
    "....XXX.XXX....",
    "....XXX.XXX....",
];

const VEHICLE_MASK: &[&str] = &[
    "......XXX......",
    "......XXX......",
    "......XXX......",
    ".XXX..XXX..XXX.",
    ".XXX.XXXXX.XXX.",
    ".XXX.XXXXX.XXX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XX.XXXXXXX.XX.",
    ".XXX.XXXXX.XXX.",
    ".XXX.XXXXX.XXX.",
    ".XXX..XXX..XXX.",
    ".XXX.......XXX.",
];

const AIRCRAFT_MASK: &[&str] = &[
    ".......X.......",
    "......XXX......",
    "......XXX......",
    "......XXX......",
    ".....XXXXX.....",
    "....XXXXXXX....",
    "...XXXXXXXXX...",
    "..XXXXXXXXXXX..",
    ".XXXXXXXXXXXXX.",
    "XXXXXXXXXXXXXXX",
    "XX...XXXXX...XX",
    ".....XXXXX.....",
    "......XXX......",
    "....XXXXXXX....",
    "...XXXXXXXXX...",
    "...XX.XXX.XX...",
    "......XXX......",
];

/// Naval tab icon: Anchor silhouette (user-approved for clear 16px readability).
const ANCHOR_MASK: &[&str] = &[
    "......XXX......",
    ".....XX.XX.....",
    "......XXX......",
    "...XXXXXXXXX...",
    "...XXXXXXXXX...",
    "......XXX......",
    "......XXX......",
    "......XXX......",
    ".X....XXX....X.",
    "XXX...XXX...XXX",
    ".XX...XXX...XX.",
    "..XX..XXX..XX..",
    "...XXX...XXX...",
    "....XXXXXXX....",
    ".....XXXXX.....",
    ".......X.......",
];

const TAB_MASKS: [&[&str]; 6] = [
    BUILDING_MASK,
    DEFENSE_MASK,
    INFANTRY_MASK,
    VEHICLE_MASK,
    AIRCRAFT_MASK,
    ANCHOR_MASK,
];

#[derive(Clone, Copy)]
struct IconPalette {
    fill: [u8; 3],
    hi: [u8; 3],
    edge: [u8; 3],
    shadow: [u8; 3],
}

#[derive(Clone, Copy)]
struct SynthStyle {
    idle: IconPalette,
    active: IconPalette,
    flash_idle: IconPalette,
    flash_active: IconPalette,
    /// Multiplicative + additive lift for active/selected tab plate.
    plate_gain: [f32; 3],
    plate_bias: [f32; 3],
    /// Vertical divider groove and flank sheen.
    groove: [u8; 3],
    flank_add: [i16; 3],
}

fn fallback_style(theme: SidebarTheme) -> SynthStyle {
    match theme {
        SidebarTheme::Allied => SynthStyle {
            idle: IconPalette {
                fill: [12, 48, 178],
                hi: [56, 128, 224],
                edge: [136, 218, 255],
                shadow: [6, 22, 108],
            },
            active: IconPalette {
                fill: [12, 104, 224],
                hi: [52, 156, 250],
                edge: [196, 250, 255],
                shadow: [4, 58, 162],
            },
            flash_idle: IconPalette {
                fill: [48, 136, 236],
                hi: [120, 200, 255],
                edge: [224, 252, 255],
                shadow: [10, 48, 132],
            },
            flash_active: IconPalette {
                fill: [92, 184, 255],
                hi: [180, 232, 255],
                edge: [255, 255, 255],
                shadow: [20, 92, 188],
            },
            plate_gain: [1.45, 1.38, 1.12],
            plate_bias: [62.0, 68.0, 30.0],
            groove: [12, 26, 64],
            flank_add: [40, 55, 55],
        },
        SidebarTheme::Yuri => SynthStyle {
            idle: IconPalette {
                fill: [164, 72, 228],
                hi: [214, 138, 255],
                edge: [52, 14, 82],
                shadow: [220, 192, 240],
            },
            active: IconPalette {
                fill: [212, 144, 255],
                hi: [246, 210, 255],
                edge: [96, 26, 148],
                shadow: [64, 18, 98],
            },
            flash_idle: IconPalette {
                fill: [218, 138, 255],
                hi: [248, 206, 255],
                edge: [86, 24, 128],
                shadow: [220, 192, 240],
            },
            flash_active: IconPalette {
                fill: [244, 198, 255],
                hi: [255, 240, 255],
                edge: [120, 44, 176],
                shadow: [88, 30, 132],
            },
            plate_gain: [1.22, 1.18, 1.28],
            plate_bias: [24.0, 16.0, 34.0],
            groove: [24, 14, 34],
            flank_add: [26, 18, 34],
        },
        SidebarTheme::Soviet => SynthStyle {
            idle: IconPalette {
                fill: [208, 16, 18],
                hi: [244, 68, 52],
                edge: [86, 0, 0],
                shadow: [220, 212, 212],
            },
            active: IconPalette {
                fill: [252, 196, 20],
                hi: [255, 246, 108],
                edge: [164, 58, 6],
                shadow: [108, 34, 4],
            },
            flash_idle: IconPalette {
                fill: [246, 126, 24],
                hi: [255, 196, 72],
                edge: [120, 32, 0],
                shadow: [220, 212, 212],
            },
            flash_active: IconPalette {
                fill: [255, 234, 96],
                hi: [255, 254, 196],
                edge: [188, 92, 14],
                shadow: [132, 54, 8],
            },
            plate_gain: [1.20, 1.20, 1.18],
            plate_bias: [22.0, 22.0, 20.0],
            groove: [24, 22, 22],
            flank_add: [26, 26, 24],
        },
    }
}

fn pixel_at(entry: &RenderedChromeEntry, x: u32, y: u32) -> [u8; 4] {
    let off = ((y * entry.width + x) * 4) as usize;
    [
        entry.rgba[off],
        entry.rgba[off + 1],
        entry.rgba[off + 2],
        entry.rgba[off + 3],
    ]
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn lift_rgb(c: [u8; 3], factor: f32, add: f32) -> [u8; 3] {
    [
        clamp_u8(f32::from(c[0]) * factor + add),
        clamp_u8(f32::from(c[1]) * factor + add),
        clamp_u8(f32::from(c[2]) * factor + add),
    ]
}

fn dark_rgb(c: [u8; 3], factor: f32) -> [u8; 3] {
    [
        clamp_u8(f32::from(c[0]) * factor),
        clamp_u8(f32::from(c[1]) * factor),
        clamp_u8(f32::from(c[2]) * factor),
    ]
}

/// Sample icon fill color by comparing `icon_frame` against `blank_frame` in the
/// central icon area, returning `(fill, hi, edge, shadow)` when enough icon
/// pixels differ clearly from the blank plate.
fn sample_icon_palette(
    icon_frame: &RenderedChromeEntry,
    blank_frame: &RenderedChromeEntry,
) -> Option<IconPalette> {
    let w = icon_frame.width.min(blank_frame.width);
    let h = icon_frame.height.min(blank_frame.height);
    if w < 10 || h < 10 {
        return None;
    }
    let mut colors: Vec<[u8; 3]> = Vec::new();
    for y in 4..(h.saturating_sub(4)) {
        for x in 4..(w.saturating_sub(4)) {
            let p = pixel_at(icon_frame, x, y);
            let b = pixel_at(blank_frame, x, y);
            if p[3] < 128 || b[3] < 128 {
                continue;
            }
            let diff = (i32::from(p[0]) - i32::from(b[0])).abs()
                + (i32::from(p[1]) - i32::from(b[1])).abs()
                + (i32::from(p[2]) - i32::from(b[2])).abs();
            if diff >= 52 {
                colors.push([p[0], p[1], p[2]]);
            }
        }
    }
    if colors.len() < 12 {
        return None;
    }
    // Sort by luminance to pick representative body (70th percentile),
    // highlight (92nd percentile), and dark contour (10th percentile).
    colors.sort_by_key(|c| u32::from(c[0]) * 30 + u32::from(c[1]) * 59 + u32::from(c[2]) * 11);
    let fill = colors[(colors.len() * 70) / 100];
    let hi = colors[(colors.len() * 92) / 100];
    let dark = colors[(colors.len() * 10) / 100];
    let body_luma =
        (u32::from(fill[0]) * 30 + u32::from(fill[1]) * 59 + u32::from(fill[2]) * 11) / 100;
    let edge = if body_luma < 90 {
        // Dark body (like Allied deep blue): use a bright rim so it stays readable.
        lift_rgb(hi, 1.18, 42.0)
    } else {
        dark_rgb(dark, 0.72)
    };
    let shadow = dark_rgb(fill, 0.55);
    Some(IconPalette {
        fill,
        hi: lift_rgb(hi, 1.08, 12.0),
        edge,
        shadow,
    })
}

fn derive_style(
    theme: SidebarTheme,
    tab0_idle: Option<&RenderedChromeEntry>,
    tab0_active: Option<&RenderedChromeEntry>,
    tab0_blank: Option<&RenderedChromeEntry>,
) -> SynthStyle {
    let mut style = fallback_style(theme);
    if let Some(blank) = tab0_blank {
        if let Some(idle) = tab0_idle.and_then(|f| sample_icon_palette(f, blank)) {
            style.idle = idle;
            style.flash_idle = IconPalette {
                fill: lift_rgb(idle.fill, 1.18, 28.0),
                hi: lift_rgb(idle.hi, 1.15, 36.0),
                edge: idle.edge,
                shadow: idle.shadow,
            };
        }
        if let Some(active) = tab0_active.and_then(|f| sample_icon_palette(f, blank)) {
            style.active = active;
            style.flash_active = IconPalette {
                fill: lift_rgb(active.fill, 1.12, 24.0),
                hi: lift_rgb(active.hi, 1.08, 28.0),
                edge: active.edge,
                shadow: active.shadow,
            };
        }
    }
    style
}

fn build_continuous_bay(blanks: [&RenderedChromeEntry; 4], pitch: u32) -> (Vec<u8>, u32, u32) {
    let tab_w = blanks[0].width.max(1);
    let bay_h = blanks.iter().map(|b| b.height).max().unwrap_or(28).max(1);
    let bay_w = pitch * 3 + tab_w;
    let mut rgba = vec![0u8; (bay_w * bay_h * 4) as usize];

    // Composite the 4 native blank tab frames at their exact native pitch.
    for (i, blank) in blanks.iter().enumerate() {
        let ox = (i as u32) * pitch;
        for y in 0..blank.height.min(bay_h) {
            for x in 0..blank.width {
                let dst_x = ox + x;
                if dst_x >= bay_w {
                    continue;
                }
                let p = pixel_at(blank, x, y);
                if p[3] >= 128 {
                    let off = ((y * bay_w + dst_x) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&p);
                }
            }
        }
    }

    // Heal the 3 original 4-tab vertical divider seams while keeping the alpha contour.
    let heal_half: u32 = if pitch <= 29 { 4 } else { 3 };
    for seam_idx in 1..=3u32 {
        let sx = seam_idx * pitch;
        let lx = sx.saturating_sub(heal_half);
        let rx = (sx + heal_half).min(bay_w.saturating_sub(1));
        if rx <= lx + 1 {
            continue;
        }
        for y in 0..bay_h {
            let lo = ((y * bay_w + lx) * 4) as usize;
            let ro = ((y * bay_w + rx) * 4) as usize;
            let pl = [rgba[lo], rgba[lo + 1], rgba[lo + 2], rgba[lo + 3]];
            let pr = [rgba[ro], rgba[ro + 1], rgba[ro + 2], rgba[ro + 3]];
            if pl[3] < 64 && pr[3] < 64 {
                continue;
            }
            let span = (rx - lx) as f32;
            for x in (lx + 1)..rx {
                let t = (x - lx) as f32 / span;
                let off = ((y * bay_w + x) * 4) as usize;
                for c in 0..4 {
                    let v = f32::from(pl[c]) * (1.0 - t) + f32::from(pr[c]) * t;
                    rgba[off + c] = clamp_u8(v);
                }
            }
        }
    }

    (rgba, bay_w, bay_h)
}

fn slice_bay(
    bay: &[u8],
    bay_w: u32,
    bay_h: u32,
    x0: u32,
    w: u32,
    brighten: Option<([f32; 3], [f32; 3])>,
    left_divider: bool,
    right_divider: bool,
    style: SynthStyle,
) -> Vec<u8> {
    let mut out = vec![0u8; (w * bay_h * 4) as usize];
    for y in 0..bay_h {
        for x in 0..w {
            let src_off = ((y * bay_w + (x0 + x)) * 4) as usize;
            let dst_off = ((y * w + x) * 4) as usize;
            let mut p = [
                bay[src_off],
                bay[src_off + 1],
                bay[src_off + 2],
                bay[src_off + 3],
            ];
            if let Some((gain, bias)) = brighten
                && p[3] >= 128
                && u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]) > 50
            {
                p[0] = clamp_u8(f32::from(p[0]) * gain[0] + bias[0]);
                p[1] = clamp_u8(f32::from(p[1]) * gain[1] + bias[1]);
                p[2] = clamp_u8(f32::from(p[2]) * gain[2] + bias[2]);
            }
            out[dst_off..dst_off + 4].copy_from_slice(&p);
        }
        // Crisp 1px vertical bevel dividers clipped strictly to opaque button pixels.
        if left_divider && w >= 2 {
            let off = ((y * w) * 4) as usize;
            if out[off + 3] >= 128 {
                for c in 0..3 {
                    out[off + c] =
                        (i16::from(out[off + c]) + style.flank_add[c]).clamp(0, 255) as u8;
                }
            }
        }
        if right_divider && w >= 2 {
            let groove_off = ((y * w + (w - 1)) * 4) as usize;
            if out[groove_off + 3] >= 128 {
                out[groove_off] = style.groove[0];
                out[groove_off + 1] = style.groove[1];
                out[groove_off + 2] = style.groove[2];
                out[groove_off + 3] = 255;
            }
            let flank_off = ((y * w + (w - 2)) * 4) as usize;
            if out[flank_off + 3] >= 128 {
                for c in 0..3 {
                    out[flank_off + c] = (i16::from(out[flank_off + c]) + style.flank_add[c] / 2)
                        .clamp(0, 255) as u8;
                }
            }
        }
    }
    out
}

fn alpha_blend(dst: &mut [u8], src: [u8; 4]) {
    let sa = f32::from(src[3]) / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = f32::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = (f32::from(src[c]) * sa + f32::from(dst[c]) * da * (1.0 - sa)) / out_a;
        dst[c] = clamp_u8(v);
    }
    dst[3] = clamp_u8(out_a * 255.0);
}

fn render_icon_rgba(mask: &[&str], pal: IconPalette) -> (Vec<u8>, u32, u32) {
    let mh = mask.len() as i32;
    let mw = mask.first().map_or(0, |r| r.len()) as i32;
    let iw = (mw + 2) as u32;
    let ih = (mh + 2) as u32;
    let mut rgba = vec![0u8; (iw * ih * 4) as usize];

    let is_set = |x: i32, y: i32| -> bool {
        if x < 0 || y < 0 || x >= mw || y >= mh {
            return false;
        }
        mask[y as usize].as_bytes().get(x as usize) == Some(&b'X')
    };

    // Pass 1: 1px outline around icon pixels.
    for y in -1..=mh {
        for x in -1..=mw {
            if is_set(x, y) {
                continue;
            }
            let touches =
                is_set(x - 1, y) || is_set(x + 1, y) || is_set(x, y - 1) || is_set(x, y + 1);
            if !touches {
                continue;
            }
            let ix = (x + 1) as u32;
            let iy = (y + 1) as u32;
            let off = ((iy * iw + ix) * 4) as usize;
            let has_tl = is_set(x - 1, y) || is_set(x, y - 1);
            let c = if has_tl { pal.edge } else { pal.shadow };
            rgba[off..off + 4].copy_from_slice(&[c[0], c[1], c[2], 225]);
        }
    }

    // Pass 2: icon interior pixels with highlight/shadow gradient.
    for y in 0..mh {
        for x in 0..mw {
            if !is_set(x, y) {
                continue;
            }
            let is_inner =
                is_set(x - 1, y) && is_set(x + 1, y) && is_set(x, y - 1) && is_set(x, y + 1);
            let c = if is_inner && (y as f32) < (mh as f32) * 0.65 {
                pal.hi
            } else if (y as f32) > (mh as f32) * 0.78 {
                [
                    clamp_u8(f32::from(pal.fill[0]) * 0.88 + f32::from(pal.shadow[0]) * 0.12),
                    clamp_u8(f32::from(pal.fill[1]) * 0.88 + f32::from(pal.shadow[1]) * 0.12),
                    clamp_u8(f32::from(pal.fill[2]) * 0.88 + f32::from(pal.shadow[2]) * 0.12),
                ]
            } else {
                pal.fill
            };
            let ix = (x + 1) as u32;
            let iy = (y + 1) as u32;
            let off = ((iy * iw + ix) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }

    (rgba, iw, ih)
}

fn stamp_icon_centered(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    mask: &[&str],
    pal: IconPalette,
    nudge_x: i32,
) {
    let (icon, iw, ih) = render_icon_rgba(mask, pal);
    let max_w = dst_w.saturating_sub(4).max(1);
    let max_h = dst_h.saturating_sub(8).max(1);
    let scale = (max_w as f32 / iw as f32)
        .min(max_h as f32 / ih as f32)
        .min(1.0);
    let target_w = ((iw as f32 * scale).round() as u32).max(1);
    let target_h = ((ih as f32 * scale).round() as u32).max(1);

    let ox = ((dst_w as i32 - target_w as i32) / 2 + nudge_x).max(0) as u32;
    let oy = ((dst_h as i32 - target_h as i32) / 2).max(0) as u32;

    // Bilinear downscale & alpha composite onto button slice.
    for ty in 0..target_h {
        let dy = oy + ty;
        if dy >= dst_h {
            continue;
        }
        let sy_f = (ty as f32 + 0.5) * (ih as f32 / target_h as f32) - 0.5;
        let sy0 = sy_f.floor().clamp(0.0, (ih - 1) as f32) as u32;
        let sy1 = (sy0 + 1).min(ih - 1);
        let fy = (sy_f - sy0 as f32).clamp(0.0, 1.0);
        for tx in 0..target_w {
            let dx = ox + tx;
            if dx >= dst_w {
                continue;
            }
            let sx_f = (tx as f32 + 0.5) * (iw as f32 / target_w as f32) - 0.5;
            let sx0 = sx_f.floor().clamp(0.0, (iw - 1) as f32) as u32;
            let sx1 = (sx0 + 1).min(iw - 1);
            let fx = (sx_f - sx0 as f32).clamp(0.0, 1.0);

            let sample = |x: u32, y: u32| -> [f32; 4] {
                let off = ((y * iw + x) * 4) as usize;
                let a = f32::from(icon[off + 3]) / 255.0;
                [
                    f32::from(icon[off]) * a,
                    f32::from(icon[off + 1]) * a,
                    f32::from(icon[off + 2]) * a,
                    a,
                ]
            };
            let p00 = sample(sx0, sy0);
            let p10 = sample(sx1, sy0);
            let p01 = sample(sx0, sy1);
            let p11 = sample(sx1, sy1);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let pa = p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11;
            if pa <= 0.01 {
                continue;
            }
            let src = [
                clamp_u8((p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11) / pa),
                clamp_u8((p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11) / pa),
                clamp_u8((p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11) / pa),
                clamp_u8(pa * 255.0),
            ];
            let dst_off = ((dy * dst_w + dx) * 4) as usize;
            if dst[dst_off + 3] >= 64 {
                alpha_blend(&mut dst[dst_off..dst_off + 4], src);
            }
        }
    }
}

/// Synthesize all `[6][5]` button frames from the 4 loaded native tab SHPs.
/// `native_tabs` holds `[tab00, tab01, tab02, tab03]`, each sliced by frame.
/// Returns `None` if blank frames are unavailable (e.g., stripped minimal test archives).
pub(super) fn synthesize(
    theme: SidebarTheme,
    pitch: u32,
    native_tabs: [&[Option<RenderedChromeEntry>]; 4],
) -> Option<[[RenderedChromeEntry; 5]; 6]> {
    // Prefer frame 2 (blank), falling back to frame 0 if a stripped fixture lacks frame 2.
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
    let (bay_rgba, bay_w, bay_h) = build_continuous_bay(blanks, pitch.max(1));
    let spans = six_tab_spans(bay_w);
    let style = derive_style(
        theme,
        native_tabs[0].first().and_then(Option::as_ref),
        native_tabs[0].get(1).and_then(Option::as_ref),
        native_tabs[0].get(2).and_then(Option::as_ref),
    );

    let flash_idle_plate = (
        [
            1.0 + (style.plate_gain[0] - 1.0) * 0.45,
            1.0 + (style.plate_gain[1] - 1.0) * 0.45,
            1.0 + (style.plate_gain[2] - 1.0) * 0.45,
        ],
        [
            style.plate_bias[0] * 0.45,
            style.plate_bias[1] * 0.45,
            style.plate_bias[2] * 0.45,
        ],
    );
    let flash_active_plate = (
        [
            style.plate_gain[0] * 1.08,
            style.plate_gain[1] * 1.08,
            style.plate_gain[2] * 1.08,
        ],
        [
            style.plate_bias[0] + 18.0,
            style.plate_bias[1] + 18.0,
            style.plate_bias[2] + 18.0,
        ],
    );

    let out = std::array::from_fn(|tab_idx| {
        let (x0, w) = spans[tab_idx];
        let left_div = tab_idx > 0;
        let right_div = tab_idx < 5;
        let nudge_x = if tab_idx == 0 {
            1
        } else if tab_idx == 5 {
            -1
        } else {
            0
        };
        let mask = TAB_MASKS[tab_idx];

        let make = |brighten: Option<([f32; 3], [f32; 3])>, icon: Option<IconPalette>| {
            let mut rgba = slice_bay(
                &bay_rgba, bay_w, bay_h, x0, w, brighten, left_div, right_div, style,
            );
            if let Some(pal) = icon {
                stamp_icon_centered(&mut rgba, w, bay_h, mask, pal, nudge_x);
            }
            RenderedChromeEntry {
                indices: vec![0u8; (w * bay_h) as usize],
                rgba,
                width: w,
                height: bay_h,
            }
        };

        [
            make(None, Some(style.idle)),
            make(
                Some((style.plate_gain, style.plate_bias)),
                Some(style.active),
            ),
            make(None, None),
            make(Some(flash_idle_plate), Some(style.flash_idle)),
            make(Some(flash_active_plate), Some(style.flash_active)),
        ]
    });
    Some(out)
}

/// Synthesize a 6-tab-compatible `side1.shp` (`SidebarPart::Middle`) frame so
/// the sculpted tab top rim directly above `tab00..03.shp` (and the socket
/// background behind the tabs) displays 6 clean divisions matching
/// [`six_tab_spans`] instead of the original 4-tab vertical divider notches.
///
/// Preserves the Repair/Sell buttons above the dark horizontal trough verbatim
/// by scanning upward from `tab_y` per column only across bright rim pixels.
pub(super) fn synthesize_middle_for_six_tabs(
    theme: SidebarTheme,
    side1: &RenderedChromeEntry,
    tab_x: u32,
    tab_y: u32,
    bay_w: u32,
    pitch: u32,
    native_tab0: &[Option<RenderedChromeEntry>],
) -> Option<RenderedChromeEntry> {
    let w = side1.width;
    let h = side1.height;
    if w == 0 || h == 0 || tab_x >= w || tab_y >= h || bay_w < 12 {
        return None;
    }
    let bay_end = (tab_x + bay_w).min(w);
    let actual_bay_w = bay_end.saturating_sub(tab_x);
    if actual_bay_w < 12 {
        return None;
    }

    let mut rgba = side1.rgba.clone();
    let luma_at = |buf: &[u8], x: u32, y: u32| -> u32 {
        let off = ((y * w + x) * 4) as usize;
        if buf[off + 3] < 128 {
            return 0;
        }
        (u32::from(buf[off]) * 30 + u32::from(buf[off + 1]) * 59 + u32::from(buf[off + 2]) * 11)
            / 100
    };

    // Detect the top edge of the tab bezel directly above `tab_y` at each x
    // column inside the tab bay, stopping at the dark horizontal trough below
    // Repair/Sell so those buttons and their center seam are untouched.
    let min_scan_y = tab_y.saturating_sub(11);
    let mut cap_top = vec![tab_y; actual_bay_w as usize];
    for dx in 0..actual_bay_w {
        let x = tab_x + dx;
        let mut top = tab_y;
        let mut y = tab_y;
        while y > min_scan_y {
            let next_y = y - 1;
            if luma_at(&rgba, x, next_y) >= 42 {
                top = next_y;
                y = next_y;
            } else {
                break;
            }
        }
        cap_top[dx as usize] = top;
    }

    // Old 4-tab seam columns are dark notches (often sitting 1–2px left of
    // `seam_idx * pitch` on Soviet, Yuri and mod chrome), so pull their `cap_top` up
    // to match their bright immediate flanks before healing horizontally.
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

    // Pass 1: Heal the 3 old 4-tab vertical divider notches across the tab top
    // rim and behind the tab sockets.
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
        for y in y_from..h {
            // Only heal pixels above `tab_y` when at least one flank is on the
            // bright tab rim (never smear across the dark Repair/Sell trough).
            if y < tab_y && luma_at(&rgba, lx, y) < 42 && luma_at(&rgba, rx, y) < 42 {
                continue;
            }
            let lo = ((y * w + lx) * 4) as usize;
            let ro = ((y * w + rx) * 4) as usize;
            let pl = [rgba[lo], rgba[lo + 1], rgba[lo + 2], rgba[lo + 3]];
            let pr = [rgba[ro], rgba[ro + 1], rgba[ro + 2], rgba[ro + 3]];
            if pl[3] < 64 && pr[3] < 64 {
                continue;
            }
            let span = (rx - lx) as f32;
            for x in (lx + 1)..rx {
                let t = (x - lx) as f32 / span;
                let off = ((y * w + x) * 4) as usize;
                for c in 0..4 {
                    let v = f32::from(pl[c]) * (1.0 - t) + f32::from(pr[c]) * t;
                    rgba[off + c] = clamp_u8(v);
                }
            }
        }
    }

    // Pass 2: Draw the 5 crisp new 6-tab vertical divider bevels aligned to
    // `six_tab_spans(actual_bay_w)` from the top tab rim down into the bay.
    let style = derive_style(
        theme,
        native_tab0.first().and_then(Option::as_ref),
        native_tab0.get(1).and_then(Option::as_ref),
        native_tab0.get(2).and_then(Option::as_ref),
    );
    let spans = six_tab_spans(actual_bay_w);
    for span in spans.iter().take(5) {
        let div_dx = span.0 + span.1;
        if div_dx == 0 || div_dx >= actual_bay_w {
            continue;
        }
        let div_x = tab_x + div_dx;
        let y_from = cap_top[div_dx as usize].min(cap_top[(div_dx - 1) as usize]);
        for y in y_from..h {
            // Stay strictly on bright metallic rim / tab pixels — never paint
            // bright flank highlights into the dark horizontal trough.
            if y < tab_y + 4 && luma_at(&rgba, div_x - 1, y) < 35 && luma_at(&rgba, div_x, y) < 35 {
                continue;
            }
            // Dark 1px groove on the left side of the boundary (matches slice_bay).
            let groove_off = ((y * w + (div_x - 1)) * 4) as usize;
            if rgba[groove_off + 3] >= 128 {
                rgba[groove_off] = style.groove[0];
                rgba[groove_off + 1] = style.groove[1];
                rgba[groove_off + 2] = style.groove[2];
                rgba[groove_off + 3] = 255;
            }
            // Bright left-flank highlight on the next tab's first pixel.
            let right_off = ((y * w + div_x) * 4) as usize;
            if rgba[right_off + 3] >= 128 {
                for c in 0..3 {
                    rgba[right_off + c] =
                        (i16::from(rgba[right_off + c]) + style.flank_add[c]).clamp(0, 255) as u8;
                }
            }
            // Subtle right-flank highlight on the previous tab's inner edge.
            if div_x >= tab_x + 2 {
                let left_flank_off = ((y * w + (div_x - 2)) * 4) as usize;
                if rgba[left_flank_off + 3] >= 128 {
                    for c in 0..3 {
                        rgba[left_flank_off + c] = (i16::from(rgba[left_flank_off + c])
                            + style.flank_add[c] / 2)
                            .clamp(0, 255) as u8;
                    }
                }
            }
        }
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
        for px in buf.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        RenderedChromeEntry {
            indices: vec![0u8; (w * h) as usize],
            rgba: buf,
            width: w,
            height: h,
        }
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
            let synth = synthesize(theme, pitch, [&frames, &frames, &frames, &frames])
                .expect("6-tab chrome should synthesize");
            let total_w: u32 = synth.iter().map(|tab| tab[0].width).sum();
            assert_eq!(total_w, pitch * 3 + tab_w);
            // Idle (frame 0) and Active (frame 1) must differ from blank (frame 2) on Naval Anchor tab.
            assert_ne!(synth[5][0].rgba, synth[5][2].rgba);
            assert_ne!(synth[5][1].rgba, synth[5][0].rgba);
        }
    }

    #[test]
    fn synthesize_middle_heals_four_tab_top_notches_and_draws_six_tab_dividers() {
        let w = 168u32;
        let h = 69u32;
        let tab_x = 20u32;
        let tab_y = 39u32;
        let pitch = 32u32;
        let bay_w = 128u32;

        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let set_px = |buf: &mut [u8], x: u32, y: u32, c: [u8; 4]| {
            let off = ((y * w + x) * 4) as usize;
            buf[off..off + 4].copy_from_slice(&c);
        };
        for y in 0..h {
            for x in 0..w {
                let c = if y < 31 {
                    // Repair/Sell area above trough, with a center vertical seam at X=84.
                    if x == 84 {
                        [12, 12, 12, 255]
                    } else {
                        [150, 150, 150, 255]
                    }
                } else if y < 34 {
                    // Dark horizontal trough separating Repair/Sell from tabs.
                    [16, 16, 16, 255]
                } else {
                    // Bright metallic tab cap + tab sockets (Y=34..69).
                    [160, 165, 170, 255]
                };
                set_px(&mut rgba, x, y, c);
            }
        }
        // Stamp the 3 old 4-tab dark vertical divider notches across Y=34..69.
        for seam in 1..=3u32 {
            let sx = tab_x + seam * pitch;
            for y in 34..h {
                set_px(&mut rgba, sx, y, [10, 10, 10, 255]);
            }
        }
        let side1 = RenderedChromeEntry {
            indices: vec![0u8; (w * h) as usize],
            rgba,
            width: w,
            height: h,
        };
        let patched = synthesize_middle_for_six_tabs(
            SidebarTheme::Soviet,
            &side1,
            tab_x,
            tab_y,
            bay_w,
            pitch,
            &[],
        )
        .expect("side1 should synthesize for 6-tab mode");

        // 1. Repair/Sell center seam above the dark trough must remain untouched.
        assert_eq!(pixel_at(&patched, 84, 20), [12, 12, 12, 255]);

        // 2. Old 4-tab divider notch at tab_x + 32 (= 52) on the upper rim (Y=36)
        //    must be healed back to bright metal (not dark groove).
        let healed = pixel_at(&patched, tab_x + pitch, 36);
        assert!(
            healed[0] > 100 && healed[1] > 100,
            "old 4-tab seam at x={} must be healed, got {:?}",
            tab_x + pitch,
            healed
        );

        // 3. All 5 new 6-tab dividers must draw crisp dark grooves on the upper rim (Y=36).
        let spans = six_tab_spans(bay_w);
        for span in spans.iter().take(5) {
            let div_x = tab_x + span.0 + span.1 - 1;
            let groove = pixel_at(&patched, div_x, 36);
            assert!(
                groove[0] < 50 && groove[1] < 50 && groove[2] < 50,
                "new 6-tab groove expected at x={}, got {:?}",
                div_x,
                groove
            );
        }
    }
}
