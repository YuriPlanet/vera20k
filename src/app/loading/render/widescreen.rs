use super::*;

use crate::render::bit_font::TextWeight;
const INK: [u8; 3] = [240, 233, 216];

struct Line<'a> {
    text: &'a str,
    x: f32,
    y: f32,
    size: f32,
    color: [u8; 3],
}

// Keep the active font and CSF. If the copy cannot fit, use the native page.
fn lines<'a>(
    font: &BitFont,
    c: &'a CampaignLoadingPresentation,
    original: [u8; 3],
) -> Option<Vec<Line<'a>>> {
    let mut out = Vec::new();
    if let Some(title) = c.title.as_deref() {
        // Heuristic: try " - ", then a UIName prefix, otherwise keep one title line.
        let (name, place) = title
            .split_once(" - ")
            .or_else(|| {
                let name = c.mission_name.as_str();
                if name.is_empty() {
                    return None;
                }
                title.strip_prefix(name).map(|tail| {
                    (
                        name,
                        tail.trim_start_matches(|c: char| {
                            c.is_whitespace() || c.is_ascii_punctuation() || "：—–，".contains(c)
                        }),
                    )
                })
            })
            .unwrap_or((title, ""));
        let place_x = 1050. - font.text_width(place) as f32;
        let name_w = font.text_width_weighted(name, TextWeight::Bold) as f32;
        let size = if 24. + 2. * name_w + 4. <= place_x {
            2.
        } else {
            1.
        };
        if 24. + size * name_w + 4. > place_x {
            return None;
        }
        out.push(Line {
            text: name,
            x: 24.,
            y: 4.,
            size,
            color: INK,
        });
        if !place.is_empty() {
            out.push(Line {
                text: place,
                x: place_x,
                y: 15.,
                size: 1.,
                color: [206, 200, 188],
            })
        }
    }
    let mut y = 63;
    for objective in c.briefing.as_deref().unwrap_or("").lines() {
        let mut body = objective.trim();
        if let Some((i, sep)) = body.char_indices().find(|(_, c)| matches!(c, ':' | '：')) {
            let (label, rest) = body.split_at(i + sep.len_utf8());
            if font.text_width(label) > 236 || y + 17 > 540 {
                return None;
            }
            out.push(Line {
                text: label,
                x: 20.,
                y: y as f32,
                size: 1.,
                color: c.theme.map_or(original, |t| t.label),
            });
            body = rest.trim_start();
            y += 22;
        }
        while !body.is_empty() {
            if y + 17 > 540 {
                return None;
            }
            let mut cut = body.len();
            if font.text_width(body) > 236 {
                let mut fitting = 0;
                let mut space = None;
                for (i, ch) in body.char_indices() {
                    if ch == ' ' {
                        space = Some(i)
                    }
                    let end = i + ch.len_utf8();
                    if font.text_width(&body[..end]) > 236 {
                        break;
                    }
                    fitting = end;
                }
                cut = if body.is_ascii() {
                    space.unwrap_or(fitting)
                } else {
                    fitting
                };
                if cut == 0 {
                    return None;
                }
            }
            out.push(Line {
                text: &body[..cut],
                x: 20.,
                y: y as f32,
                size: 1.,
                color: INK,
            });
            body = body[cut..].trim_start();
            y += 19;
        }
        y += 12;
    }
    Some(out)
}

pub(super) fn plan(
    font: &BitFont,
    c: &CampaignLoadingPresentation,
    page: LoadingScreenEntry,
    meter: LoadingScreenEntry,
    aperture: [u32; 2],
    original: [u8; 3],
    progress: &LoadingProgressState,
    [w, h]: [u32; 2],
    elapsed: Option<u64>,
) -> Option<NativeLoadingFramePlan> {
    let copy = lines(font, c, original)?;
    let ready = elapsed.is_some();
    let sx = w as f32 / 1067.;
    let sy = h as f32 / 600.;
    let mut instances = Vec::with_capacity(3);
    let width = page.pixel_size[0];
    let height = page.pixel_size[1];
    let bar_top = height - meter.pixel_size[1];
    let mut body = page;
    body.uv_size[1] *= bar_top / height;
    push_entry_scaled(
        &mut instances,
        body,
        [0., 0.],
        [w as f32, bar_top * sy],
        BACKGROUND_DEPTH,
        [1.; 3],
    );
    let mut dark = page;
    dark.uv_origin[1] += body.uv_size[1];
    dark.uv_size[1] *= meter.pixel_size[1] / height;
    let cut = aperture[0] as f32
        + progress.fill_width_gamemd_ftol_positive_domain(aperture[1] - aperture[0]) as f32;
    let cut = if ready { width } else { cut };
    // Adjacent slices of one housing. There is no second bar over the panel.
    if ready {
        push_entry_scaled(
            &mut instances,
            dark,
            [0., bar_top * sy],
            [w as f32, meter.pixel_size[1] * sy],
            BACKGROUND_DEPTH,
            [1.; 3],
        );
    }
    for (mut art, start, end) in [(meter, 0., cut), (dark, cut, width)] {
        if ready && start > 0.0 {
            continue;
        }
        art.uv_origin[0] += art.uv_size[0] * start / width;
        art.uv_size[0] *= (end - start) / width;
        push_entry_scaled(
            &mut instances,
            art,
            [start * sx, bar_top * sy],
            [(end - start) * sx, meter.pixel_size[1] * sy],
            if ready {
                BACKGROUND_DEPTH - 0.01
            } else {
                BACKGROUND_DEPTH
            },
            [1.; 3],
        );
        if ready && let Some(lamp) = instances.last_mut() {
            lamp.alpha = 0.38;
        }
    }
    let mut glyphs = Vec::new();
    for line in copy {
        for (offset, color, z) in [(line.size, [0, 0, 0], 0.52), (0., line.color, 0.50)] {
            glyphs.extend(font.build_text_weighted(
                line.text,
                [(line.x + offset) * sx, (line.y + offset) * sy],
                line.size * sy,
                z,
                color.map(|v| v as f32 / 255.),
                [0., 0.],
                if line.y == 4. {
                    TextWeight::Bold
                } else {
                    TextWeight::Regular
                },
            ));
        }
    }
    let text = ShellTextDraw {
        instances: glyphs,
        scissor: ScissorRect { x: 0, y: 0, w, h },
    };
    let mut text_draws = vec![NativeLoadingTextDraw {
        backing: Vec::new(),
        text,
    }];
    if let Some(ms) = elapsed {
        let rows = crate::render::loading_screen_chrome::GLASS_ROWS;
        text_draws.push(prompt(
            font,
            [w, h],
            (bar_top + rows.start as f32) * sy,
            (bar_top + rows.end as f32) * sy,
            (aperture[1] - aperture[0]) as f32 * sx,
            ms,
        ));
    }
    Some(NativeLoadingFramePlan {
        wide: Vec::new(),
        instances,
        text_draws,
    })
}

pub(super) fn fits(font: &BitFont, c: &CampaignLoadingPresentation) -> bool {
    lines(font, c, [255; 3]).is_some()
}

fn prompt(
    font: &BitFont,
    [w, h]: [u32; 2],
    top: f32,
    bottom: f32,
    span: f32,
    elapsed_ms: u64,
) -> NativeLoadingTextDraw {
    let prompt = crate::i18n::tr("VERA:CampaignContinue");
    let phase = (elapsed_ms % 1800) as f32 / 1800.;
    let high = 0.5 + 0.5 * (phase * std::f32::consts::TAU).cos();
    let ink = [247., 235., 222.].map(|v| v / 255. * (0.76 + 0.24 * high));
    let outline = (h as f32 / 1080.).round().clamp(1., 2.);
    let px = h as f32 / 600.;
    let usable = bottom - top - 2. * (outline + (1.5 * px).ceil());
    let measure = |glyphs: &[SpriteInstance]| {
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for g in glyphs {
            for i in 0..2 {
                low[i] = low[i].min(g.position[i]);
                high[i] = high[i].max(g.position[i] + g.size[i]);
            }
        }
        (low, high)
    };
    let build = |scale: f32| {
        let mut x = 0.0;
        let mut storage = [0; 4];
        let mut glyphs = Vec::new();
        for ch in prompt.chars() {
            let text = ch.encode_utf8(&mut storage);
            glyphs.extend(font.build_text_weighted(
                text,
                [x, 0.],
                scale,
                0.12,
                ink,
                [0.; 2],
                TextWeight::Bold,
            ));
            x += (font.text_width_weighted(text, TextWeight::Bold) as f32 + 1.15) * scale;
        }
        glyphs
    };
    let mut glyphs = build(px);
    let (lo, hi) = measure(&glyphs);
    let scale = px * (usable / (hi[1] - lo[1])).min(1.);
    if scale >= 0.85 && scale < px {
        glyphs = build(scale);
    }
    let (lo, hi) = measure(&glyphs);
    let height = hi[1] - lo[1];
    let inside = height >= 10. && height <= usable && hi[0] - lo[0] + 2. * outline <= span;
    if !inside {
        let width = font.text_width_weighted(&prompt, TextWeight::Bold).max(1) as f32;
        glyphs = font.build_text_weighted(
            &prompt,
            [0.; 2],
            px.min(w as f32 * 0.96 / width),
            0.12,
            ink,
            [0.; 2],
            TextWeight::Bold,
        );
    }
    let (lo, hi) = measure(&glyphs);
    let center = [
        w as f32 * 0.5,
        if inside {
            (top + bottom) * 0.5
        } else {
            top - 32. * px
        },
    ];
    for g in &mut glyphs {
        for i in 0..2 {
            g.position[i] += center[i] - (lo[i] + hi[i]) * 0.5;
        }
    }
    let mut instances = Vec::new();
    for [x, y] in [
        [-1., -1.],
        [0., -1.],
        [1., -1.],
        [-1., 0.],
        [1., 0.],
        [-1., 1.],
        [0., 1.],
        [1., 1.],
    ] {
        instances.extend(glyphs.iter().map(|g| SpriteInstance {
            position: [g.position[0] + x * outline, g.position[1] + y * outline],
            depth: 0.14,
            tint: [0.018, 0.014, 0.018],
            ..*g
        }));
    }
    instances.extend(glyphs);
    NativeLoadingTextDraw {
        backing: Vec::new(),
        text: ShellTextDraw {
            instances,
            scissor: ScissorRect { x: 0, y: 0, w, h },
        },
    }
}
