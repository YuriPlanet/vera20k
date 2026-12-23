//! Optional 16:9 campaign artwork derived from the mission's decoded stock pieces.
use super::{
    CAMPAIGN_BACKGROUND_LABEL, CAMPAIGN_BAR_BACKGROUND_LABEL, CAMPAIGN_PROGRESS_LABEL, ChromePiece,
};

pub(super) const PAGE: &str = "__wide_campaign_page";
pub(super) const METER: &str = "__wide_campaign_meter";
use crate::render::campaign_ui::Theme;
const W: usize = 1067;
pub const GLASS_ROWS: std::ops::Range<usize> = 13..36;
fn rgba([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

fn pixel(piece: &ChromePiece, x: usize, y: usize) -> Option<[u8; 4]> {
    if x >= piece.width as usize || y >= piece.height as usize {
        return None;
    }
    let i = (y * piece.width as usize + x) * 4;
    piece.rgba.get(i..i + 4)?.try_into().ok()
}

fn opaque(p: [u8; 4]) -> [u8; 4] {
    match p {
        [_, _, _, 0] => [0, 0, 0, 255],
        _ => p,
    }
}

// Keep both cable ends and caps. Insert eleven complete 23-pixel cells at
// the same seam in the housing and fill. Right-hand ribs end on source x735.
fn housing_column(x: usize) -> usize {
    match x {
        0..66 => x,
        66..159 => 66 + (x - 66) % 72,
        159..404 => x - 7,
        404..657 => 374 + (x - 404) % 23,
        657..908 => x - 260,
        908..1003 => 656 + (x - 908 + 65) % 80,
        _ => x - 267,
    }
}

fn panel_grid(x: usize, y: usize, grid: Option<[u8; 3]>) -> [u8; 4] {
    let vertical = [14, 177, 339, 502, 664, 827, 989]
        .iter()
        .any(|&line| x == line || x == line + 1);
    let horizontal = [109, 239, 373, 503]
        .iter()
        .any(|&line| y == line || y == line + 1);
    let base = if let Some(g) = grid {
        let gain = if vertical || horizontal { 1. } else { 0.16 };
        g.map(|v| v as f32 * gain)
    } else if vertical || horizontal {
        [84., 14., 10.]
    } else {
        [9., 3., 3.]
    };
    let gain = 0.45 + 0.55 * (x as f32 / 277.).min(1.);
    let [r, g, b] = base.map(|v| (v * gain) as u8);
    [r, g, b, 255]
}

fn page_pixel(
    x: usize,
    y: usize,
    body: &ChromePiece,
    theme: Theme,
    grid: Option<[u8; 3]>,
) -> [u8; 4] {
    if y < 45 {
        if y == 44 {
            return rgba(theme.accent);
        }
        if y == 43 {
            return rgba(theme.dark);
        }
        let edge = 12 - ((y.saturating_sub(27) * 10 + 7) / 15);
        if x == edge {
            return rgba(theme.edge);
        }
        if x < edge {
            return rgba(theme.tab);
        }
        return [16, 14, 15, 255];
    }
    if (276..=1061).contains(&x) && (46..=553).contains(&y) {
        if x == 276 || x == 1061 || y == 46 || y == 553 {
            return rgba(theme.line);
        }
        return opaque(pixel(body, x - 268, y - 38).unwrap_or_default());
    }
    let mut p = panel_grid(x, y, grid);
    if (47..=552).contains(&y) {
        let end = 268 - 57usize.saturating_sub(y) - y.saturating_sub(542);
        if (8..=end).contains(&x) {
            if (9..=256).contains(&x) && (48..=50).contains(&y) {
                return rgba(theme.accent);
            }
            if x == 8 || x == end || y == 47 || y == 552 {
                return rgba(theme.line);
            }
            let (panel, alpha) = if grid.is_some() {
                ([18u16, 17, 18], 228)
            } else {
                ([20, 18, 19], 225)
            };
            for (channel, tint) in p[..3].iter_mut().zip(panel) {
                *channel = ((u16::from(*channel) * (255 - alpha) + tint * alpha + 127) / 255) as u8;
            }
        }
    }
    p
}

// Map the original glass lightness through
// shared lightness and chroma curves, with hue taken from the label.
fn oklab(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|channel| {
        let value = f64::from(channel) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn linear_rgb(light: f64, a: f64, b: f64) -> [f64; 3] {
    let l = (light + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (light - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (light - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

fn oklch_glass(glow: [u8; 4], hue: [f64; 2]) -> [u8; 4] {
    // (Source L, mapped L, fraction of the sRGB chroma limit at mapped L).
    const CURVE: [(f64, f64, f64); 7] = [
        (0.000000, 0.000000, 0.830825),
        (0.592218, 0.358744, 0.830825),
        (0.644718, 0.523093, 0.810211),
        (0.683908, 0.636819, 0.803507),
        (0.740496, 0.721372, 0.874250),
        (0.847097, 0.849722, 0.819689),
        (0.959819, 0.928383, 0.546565),
    ];
    let [red, green, blue, alpha] = glow;
    let [source_light, ..] = oklab([red, green, blue]);
    let high = CURVE
        .partition_point(|(source, ..)| *source < source_light)
        .clamp(1, CURVE.len() - 1);
    let (start, low_light, low_saturation) = CURVE[high - 1];
    let (end, high_light, high_saturation) = CURVE[high];
    let fraction = (source_light.clamp(start, end) - start) / (end - start);
    let light = low_light + fraction * (high_light - low_light);
    // Both curves share the same knots. On each segment, interpolation
    // in source L has the same fraction as interpolation in mapped L.
    let saturation = low_saturation + fraction * (high_saturation - low_saturation);
    let into_gamut = |chroma| linear_rgb(light, hue[0] * chroma, hue[1] * chroma);
    let mut low = 0.;
    let mut high = 0.5;
    for _ in 0..20 {
        let middle = (low + high) * 0.5;
        if into_gamut(middle)
            .iter()
            .all(|value| (-1e-8..=1.00000001).contains(value))
        {
            low = middle;
        } else {
            high = middle;
        }
    }
    let rgb = into_gamut(low * saturation);
    let [r, g, b] = rgb.map(|value| {
        let value = value.clamp(0., 1.);
        let srgb = if value <= 0.0031308 {
            12.92 * value
        } else {
            1.055 * value.powf(1. / 2.4) - 0.055
        };
        (255. * srgb).round() as u8
    });
    [r, g, b, alpha]
}

pub(super) fn prepare(
    pieces: &[ChromePiece],
    theme: Option<Theme>,
    wide: bool,
) -> Option<([ChromePiece; 2], [u32; 2])> {
    if !wide {
        return None;
    }
    let get = |name: &str, w, h| {
        pieces.iter().find(|p| {
            p.label == name && p.width == w && p.height == h && p.rgba.len() == (w * h * 4) as usize
        })
    };
    let body = get(CAMPAIGN_BACKGROUND_LABEL, 800, 520)?;
    let housing = get(CAMPAIGN_BAR_BACKGROUND_LABEL, 800, 40)?;
    let fill = get(CAMPAIGN_PROGRESS_LABEL, 456, 25)?;
    let visual_hue = theme.and_then(|theme| {
        let [_, a, b] = oklab(theme.label);
        let chroma = a.hypot(b);
        (chroma > 1e-8).then(|| {
            let (sin, cos) = 6.04_f64.to_radians().sin_cos();
            [(cos * a - sin * b) / chroma, (sin * a + cos * b) / chroma]
        })
    });
    let color_glass = |glow| visual_hue.map_or(glow, |hue| oklch_glass(glow, hue));
    let grid = theme.map(|_| {
        // Long grid segments have repeated colors; crossings hidden by the map
        // inset or the photograph must not dominate the sample.
        let mut colors = std::collections::BTreeMap::new();
        for y in [71, 201, 335, 465] {
            for x in 8..792 {
                let [r, g, b, a] = pixel(body, x, y).unwrap_or_default();
                if a > 0 && r.max(g).max(b) > 16 && r.max(g).max(b) < 120 {
                    *colors.entry([r, g, b]).or_insert(0u32) += 1;
                }
            }
        }
        colors
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map_or([52, 0, 0], |(rgb, _)| rgb)
    });
    let theme = theme.unwrap_or(Theme::CLASSIC);
    let mut page = Vec::with_capacity(W * 600 * 4);
    let mut lit = Vec::with_capacity(W * 40 * 4);
    let mut aperture = [W, 0];
    for y in 0..560 {
        for x in 0..W {
            page.extend_from_slice(&page_pixel(x, y, body, theme, grid));
        }
    }
    for y in 0..40 {
        let edges = GLASS_ROWS.contains(&y).then(|| {
            // Reflection crosses the right-hand rim on these scanlines. The
            // straight sidewall continues through it with the same silhouette.
            let contour_y = if (17..=23).contains(&y) { 25 } else { y };
            [
                glass_edge(housing, contour_y, false),
                glass_edge(housing, contour_y, true),
            ]
        });
        for x in 0..W {
            // Both states sample the exact same housing column, including at the
            // repeated ribs. The aperture is authored once in stock sprite texels.
            let column = housing_column(x);
            let mut dark = opaque(pixel(housing, column, y)?);
            // SPLDBRL frame 0: the chain spans rows 1–8, and the cables
            // trace the outer edges. Preserve the glass reflections and steel.
            let chain = (1..=8).contains(&y);
            let end_cable = y <= 34 && !(22..778).contains(&column);
            let [r, g, b, _] = dark;
            if (chain || end_cable) && r > g.saturating_add(8) && r > b.saturating_add(8) {
                dark = color_glass(dark);
            }
            let coverage = edges.as_ref().map_or(0, |[left, right]| match column {
                172..=189 => left.get(column - 172).copied().unwrap_or_default(),
                190..=610 => 255,
                611..=628 => right.get(628 - column).copied().unwrap_or_default(),
                _ => 0,
            });
            let mut light = dark;
            if coverage > 0 {
                aperture[0] = aperture[0].min(x);
                aperture[1] = aperture[1].max(x + 1);
                // Only the straight section supplies lamp color. Neither the
                // painted bevel nor transparency of SPLDBR supplies a contour.
                let u = column.saturating_sub(172);
                let u = match u {
                    0..18 => u + 23,
                    438.. => u - 23,
                    _ => u,
                };
                let glow = color_glass(pixel(fill, u, y - 12)?);
                for ((slot, base), lit) in light.iter_mut().zip(dark).zip(glow).take(3) {
                    let a = u32::from(coverage);
                    *slot = ((u32::from(base) * (255 - a) + u32::from(lit) * a + 127) / 255) as u8;
                }
            }
            page.extend_from_slice(&dark);
            lit.extend_from_slice(&light);
        }
    }
    if aperture[0] >= aperture[1] {
        return None;
    }
    Some((
        [
            ChromePiece {
                label: PAGE.into(),
                width: W as u32,
                height: 600,
                rgba: page,
            },
            ChromePiece {
                label: METER.into(),
                width: W as u32,
                height: 40,
                rgba: lit,
            },
        ],
        [aperture[0] as u32, aperture[1] as u32],
    ))
}

// Sample from metal toward glass. The brightest rim texel belongs to the cap;
// the dark glass side of that transition is fully covered. Intermediate
// texels retain the fraction of metal present in the unlit artwork.
fn glass_edge(housing: &ChromePiece, y: usize, right: bool) -> [u8; 18] {
    let intensities: [u16; 18] = std::array::from_fn(|i| {
        let x = if right { 628 - i } else { 172 + i };
        let [r, g, b, _] = pixel(housing, x, y).unwrap_or_default();
        u16::from(r) + u16::from(g) + u16::from(b)
    });
    let mut coverage = [0; 18];
    let (rim, &metal) = intensities
        .iter()
        .enumerate()
        .max_by_key(|&(_, value)| value)
        .unwrap_or((0, &0));
    let glass = intensities.iter().skip(rim).copied().min().unwrap_or(metal);
    if glass < metal {
        let range = u32::from(metal - glass);
        let mut covered = 0;
        for (slot, value) in coverage.iter_mut().zip(intensities).skip(rim + 1) {
            let level = u32::from(metal - value);
            covered = covered.max(((level * 255 + range / 2) / range) as u8);
            *slot = covered;
        }
    }
    coverage
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn campaign_modernization_requires_wide_and_complete_chrome() {
    let piece = |name: &str, width: u32, height: u32| ChromePiece {
        label: name.into(),
        width,
        height,
        rgba: vec![255; (width * height * 4) as usize],
    };
    let mut pieces = [
        piece(CAMPAIGN_BACKGROUND_LABEL, 800, 520),
        piece(CAMPAIGN_BAR_BACKGROUND_LABEL, 800, 40),
        piece(CAMPAIGN_PROGRESS_LABEL, 456, 25),
    ];
    assert!(prepare(&pieces, None, true).is_some());
    assert!(prepare(&pieces, None, false).is_none());
    pieces[2].rgba.pop();
    assert!(prepare(&pieces, None, true).is_none());
}
