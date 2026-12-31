//! Path A upper wrapper for shell controls. Bit-flag alignment, per-pixel
//! scissor clip, vertical center via measure-then-offset, per-line horizontal
//! alignment, `max_height` cutoff. Calls into `bit_font::BitFont` for glyph
//! data and wrap layout.
//!
//! VERA's own: text too long for its rect is first squeezed until it fits
//! ([`BitFont::fit_box`]); only what the tightest squeeze still leaves over
//! is cut off as gamemd cuts it. A right-panel caption flagged
//! [`ShellAlign::PANEL_FACE`] squeezes onto one line on the art it labels,
//! which is narrower than its rect.

use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::bit_font::{BitFont, Fit, LineSpan, TextRaster, TextWeight};
use crate::render::shell_text_reveal::PathAReveal;
use crate::ui::shell::geom::{RIGHT_PANEL_FACE_W, RectPx, ShellAlign};

/// Pixel-coordinate scissor rect. Apply via `wgpu::RenderPass::set_scissor_rect`.
#[derive(Copy, Clone, Debug, Default)]
pub struct ScissorRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl ScissorRect {
    /// `rect`, in the pixels its text lands on ([`BitFont::set_raster`]).
    pub fn of(rect: TextRect, raster: TextRaster) -> Self {
        let left = raster.origin[0] + rect.x as f32 * raster.scale;
        let top = raster.origin[1] + rect.y as f32 * raster.scale;
        // Both edges on whole pixels, as the text's own pixels are. HD art's
        // smooth letters fade into the pixel an edge lies in, which is theirs.
        let edges = |from: f32, length: u32| {
            let to = from + length as f32 * raster.scale;
            if crate::render::hd_switch::interface() {
                (from.floor(), to.ceil())
            } else {
                (from.round(), to.round())
            }
        };
        let ((left, right), (top, bottom)) = (edges(left, rect.w), edges(top, rect.h));
        Self {
            x: left.max(0.0) as u32,
            y: top.max(0.0) as u32,
            w: (right - left) as u32,
            h: (bottom - top) as u32,
        }
    }

    /// This clip cut to a `width` x `height` render target; `None` when
    /// nothing of it is left. wgpu refuses a scissor that leaves its target,
    /// so text laid out past the screen's edge is cut there.
    pub fn within(self, width: u32, height: u32) -> Option<Self> {
        let x = self.x.min(width);
        let y = self.y.min(height);
        let w = self.w.min(width - x);
        let h = self.h.min(height - y);
        (w > 0 && h > 0).then_some(Self { x, y, w, h })
    }
}

/// Output of `draw_in_rect_scaled`: sprite instances plus the scissor the caller
/// must set on its render pass before drawing them ([`draw_clipped`]).
pub struct ShellTextDraw {
    pub instances: Vec<SpriteInstance>,
    pub scissor: ScissorRect,
}

/// Each of `texts` from `font`, its instances in the same place of `buffers`
/// ([`BatchRenderer::create_instance_buffer`]), under its own scissor cut to
/// the `width` x `height` target the pass draws on. The pass keeps the last
/// scissor.
pub fn draw_clipped<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    font: &'a BatchTexture,
    texts: &[ShellTextDraw],
    buffers: &'a [Option<(wgpu::Buffer, u32)>],
    (width, height): (u32, u32),
) {
    for (text, buffer) in texts.iter().zip(buffers) {
        let (Some((buffer, count)), Some(clip)) = (buffer, text.scissor.within(width, height))
        else {
            continue;
        };
        pass.set_scissor_rect(clip.x, clip.y, clip.w, clip.h);
        batch.draw_with_buffer_passthrough(pass, font, buffer, *count);
    }
}

/// Pixel rect input to `draw_in_rect_scaled` -- width/height in screen pixels.
#[derive(Copy, Clone, Debug)]
pub struct TextRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl TextRect {
    /// `rect`, a negative extent read as empty.
    pub fn of(rect: RectPx) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            w: rect.w.max(0) as u32,
            h: rect.h.max(0) as u32,
        }
    }
}

/// A stretched label's rect back in the glyph atlas's native units, so Path A's
/// integer layout math (wrap, centre, line admission) runs on the numbers
/// gamemd ran on. Identity at `scale == 1.0`.
fn to_native_rect(rect: TextRect, scale: f32) -> TextRect {
    TextRect {
        x: (rect.x as f32 / scale).round() as i32,
        y: (rect.y as f32 / scale).round() as i32,
        w: (rect.w as f32 / scale).round().max(0.0) as u32,
        h: (rect.h as f32 / scale).round().max(0.0) as u32,
    }
}

/// `rect` grown to hold its own native rect at `scale` ([`to_native_rect`]),
/// whose edges rounding moves by up to half a native pixel each way.
fn holding_native(rect: TextRect, scale: f32) -> TextRect {
    let native = to_native_rect(rect, scale);
    let grown = |at: i32, length: u32, native_at: i32, native_length: u32| {
        let native_end = native_at + native_length as i32;
        let start = at.min((native_at as f32 * scale).floor() as i32);
        let end = (at + length as i32).max((native_end as f32 * scale).ceil() as i32);
        (start, (end - start) as u32)
    };
    let (x, w) = grown(rect.x, rect.w, native.x, native.w);
    let (y, h) = grown(rect.y, rect.h, native.y, native.h);
    TextRect { x, y, w, h }
}

/// How far `text` squeezes to fit `native` (VERA's own; see the module doc).
fn squeeze(
    font: &BitFont,
    text: &str,
    native: TextRect,
    flags: ShellAlign,
    weight: TextWeight,
) -> Fit {
    if flags.contains(ShellAlign::NATURAL_WRAP) {
        Fit::NONE
    } else if flags.contains(ShellAlign::SINGLE_LINE) {
        font.fit_line_weighted(text, native.w, weight)
    } else if flags.contains(ShellAlign::PANEL_FACE) {
        let face = font.fit_line_weighted(text, native.w.min(RIGHT_PANEL_FACE_W), weight);
        font.fitted(face, |font| {
            font.fit_box_weighted(text, native.w, native.h, weight)
        })
    } else {
        font.fit_box_weighted(text, native.w, native.h, weight)
    }
}

/// Vertical-centre offset for the v-centre flag.
///
/// gamemd's Path A wrapper computes `y += (rect_height - measured_height) / 2`
/// unconditionally — text taller than its rect gets a *negative* offset and
/// overhangs upward, and the per-pixel clip against the text rect is what
/// keeps it inside. VERA previously gated the offset on
/// `measured_height < rect_height`, which pinned over-tall text to the rect
/// top instead; that gate has no counterpart in the binary.
///
/// Both operands are C++ `int` there, so the division truncates toward zero
/// for negative values — which is also Rust's `i32` division.
fn vcenter_offset(rect_h: u32, measured_h: u32) -> f32 {
    ((rect_h as i32 - measured_h as i32) / 2) as f32
}

/// A line's left offset in its rect: centred or right-aligned as `flags`
/// ask, else at the left. gamemd's layouts stay unmirrored for a
/// right-to-left language, so a caption keeps beside what it labels; a
/// right-to-left line is flush with the right edge of its text's widest
/// line, `block_w`, so each line starts where the one above did.
fn line_offset(flags: ShellAlign, span: &LineSpan, rect_w: u32, block_w: u32) -> f32 {
    if span.width >= rect_w {
        0.0
    } else if flags.contains(ShellAlign::H_CENTER) {
        ((rect_w - span.width) / 2) as f32
    } else if flags.contains(ShellAlign::H_RIGHT) {
        (rect_w - span.width) as f32
    } else if span.rtl {
        block_w.min(rect_w).saturating_sub(span.width) as f32
    } else {
        0.0
    }
}

/// Path A's layout of `text` in `rect`: squeeze, wrap, centre and admit
/// lines as gamemd does, handing each admitted line's text and origin (in
/// window pixels) to `emit`. The whole text decides the squeeze, so a
/// reveal does not re-wrap.
fn layout_in_rect(
    font: &BitFont,
    text: &str,
    rect: TextRect,
    flags: ShellAlign,
    scale: f32,
    weight: TextWeight,
    mut emit: impl FnMut(&BitFont, &str, f32, f32) -> Vec<SpriteInstance>,
) -> ShellTextDraw {
    // Cut at the rect's own edge, a stretched label can lose part of its first
    // letter's side, which shows on HD art's smooth ones.
    let clip = if crate::render::hd_switch::interface() {
        holding_native(rect, scale)
    } else {
        rect
    };
    let scissor = ScissorRect::of(clip, font.raster());
    if text.is_empty() {
        return ShellTextDraw {
            instances: Vec::new(),
            scissor,
        };
    }
    let single_line = flags.contains(ShellAlign::SINGLE_LINE);
    let natural_wrap = flags.contains(ShellAlign::NATURAL_WRAP);
    let text = if single_line {
        text.split('\n').next().unwrap_or_default()
    } else {
        text
    };
    let native = to_native_rect(rect, scale);
    let fit = squeeze(font, text, native, flags, weight);
    let instances = font.fitted(fit, |font| {
        // Bound the draw with the scissor, but do not wrap a caption which
        // still has to be cut off after the tightest horizontal fit.
        let wrap_w = if single_line {
            native.w.max(font.text_width_weighted(text, weight))
        } else {
            native.w
        };
        let layout = font.wrap_layout_weighted(text, wrap_w, weight);
        let base_x = native.x as f32;
        let mut line_y = native.y as f32;
        if flags.contains(ShellAlign::V_CENTER) {
            line_y += vcenter_offset(native.h, layout.height);
        }
        let line_advance = font.cell_height();

        let mut instances: Vec<SpriteInstance> = Vec::with_capacity(text.len());
        for (line_index, span) in layout.lines.iter().enumerate() {
            // 434CD0 paints the first line before consulting max-height. Its
            // newline/wrap tails (434EC2..434ED7 /435112..435127) stop only after
            // consumed cell advances reach the nonzero limit. The raster scissor
            // clips overhanging glyph pixels; a short clip must not discard an
            // admitted line. Retail GAME.FNT has16 bitmap rows and17px cell advance.
            let consumed = if natural_wrap {
                (line_index + 1) as f32 * line_advance
            } else {
                line_index as f32 * line_advance
            };
            if native.h != 0
                && if natural_wrap {
                    consumed > native.h as f32
                } else {
                    line_index > 0 && consumed >= native.h as f32
                }
            {
                break;
            }
            let line_x_offset = line_offset(flags, span, native.w, layout.width);
            let segment = &text[span.start_byte..span.end_byte];
            instances.append(&mut emit(
                font,
                segment,
                (base_x + line_x_offset) * scale,
                line_y * scale,
            ));
            line_y += line_advance;
        }
        instances
    });
    ShellTextDraw { instances, scissor }
}

/// Path A's draw of `text` in `rect` with a glyph scale. `scale == 1.0` is
/// gamemd's 1:1 Path A draw; above it the label is laid out in the rect's
/// native units (the rect divided back by `scale`) and every glyph and
/// advance is emitted at `scale`x, so a stretched shell's caption still
/// centres in its stretched cell. The scissor stays in window pixels.
pub fn draw_in_rect_scaled(
    font: &BitFont,
    text: &str,
    rect: TextRect,
    color: [f32; 3],
    flags: ShellAlign,
    cam_offset: [f32; 2],
    depth: f32,
    scale: f32,
) -> ShellTextDraw {
    draw_in_rect_weighted(
        font,
        text,
        rect,
        color,
        flags,
        cam_offset,
        depth,
        scale,
        TextWeight::Regular,
    )
}

pub fn draw_in_rect_weighted(
    font: &BitFont,
    text: &str,
    rect: TextRect,
    color: [f32; 3],
    flags: ShellAlign,
    cam_offset: [f32; 2],
    depth: f32,
    scale: f32,
    weight: TextWeight,
) -> ShellTextDraw {
    layout_in_rect(
        font,
        text,
        rect,
        flags,
        scale,
        weight,
        |font, segment, x, y| {
            font.build_text_weighted(segment, [x, y], scale, depth, color, cam_offset, weight)
        },
    )
}

/// [`draw_in_rect_scaled`] for the kind-1 statics: their UTF-16 unit reveal
/// and tint.
pub fn draw_in_rect_path_a_scaled(
    font: &BitFont,
    text: &str,
    rect: TextRect,
    flags: ShellAlign,
    cam_offset: [f32; 2],
    depth: f32,
    reveal: PathAReveal,
    scale: f32,
) -> ShellTextDraw {
    draw_in_rect_path_a_weighted(
        font,
        text,
        rect,
        flags,
        cam_offset,
        depth,
        reveal,
        scale,
        TextWeight::Regular,
    )
}

pub fn draw_in_rect_path_a_weighted(
    font: &BitFont,
    text: &str,
    rect: TextRect,
    flags: ShellAlign,
    cam_offset: [f32; 2],
    depth: f32,
    reveal: PathAReveal,
    scale: f32,
    weight: TextWeight,
) -> ShellTextDraw {
    let mut consumed = 0u32;
    layout_in_rect(
        font,
        text,
        rect,
        flags,
        scale,
        weight,
        |font, segment, x, y| {
            let (instances, new_consumed) = font.build_text_path_a_weighted(
                segment,
                [x, y],
                scale,
                depth,
                cam_offset,
                consumed,
                reveal,
                weight,
            );
            consumed = new_consumed;
            instances
        },
    )
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::render::bit_font::tests::{make_test_font, make_test_font_with_cells};

    fn draw_in_rect(
        font: &BitFont,
        text: &str,
        rect: TextRect,
        color: [f32; 3],
        flags: ShellAlign,
        cam_offset: [f32; 2],
        depth: f32,
    ) -> ShellTextDraw {
        draw_in_rect_scaled(font, text, rect, color, flags, cam_offset, depth, 1.0)
    }

    fn draw_in_rect_path_a(
        font: &BitFont,
        text: &str,
        rect: TextRect,
        flags: ShellAlign,
        cam_offset: [f32; 2],
        depth: f32,
        reveal: PathAReveal,
    ) -> ShellTextDraw {
        draw_in_rect_path_a_scaled(font, text, rect, flags, cam_offset, depth, reveal, 1.0)
    }

    fn test_font() -> BitFont {
        make_test_font(&[(b'x' as u16, 6), (b'a' as u16, 6), (b'b' as u16, 6)], 4)
    }

    /// A stretched label's clip holds the whole of its text's own rect, which
    /// rounding to native units starts up to half a native pixel early, and
    /// grows by no more than that; a rect that needs none stays.
    #[test]
    fn a_stretched_labels_clip_holds_its_native_rect() {
        let rect = |x| TextRect {
            x,
            y: 20,
            w: 90,
            h: 36,
        };
        for x in 100..140 {
            let (native, clip) = (to_native_rect(rect(x), 1.8), holding_native(rect(x), 1.8));
            let (start, native_start) = (clip.x, native.x as f32 * 1.8);
            assert!(start as f32 <= native_start && start >= x - 1, "{x}");
            let end = start + clip.w as i32;
            let native_end = (native.x + native.w as i32) as f32 * 1.8;
            assert!(end as f32 >= native_end && end <= x + 92, "{x}");
        }
        let clip = holding_native(rect(7), 1.0);
        assert_eq!((clip.x, clip.y, clip.w, clip.h), (7, 20, 90, 36));
    }

    #[test]
    fn keyboard_description_uses_six_full_natural_lines_at_each_scale() {
        use crate::ui::shell::keyboard::KeyboardLayout;
        let ferry = include_str!("../i18n/vera20k.zh-CN.ini")
            .lines()
            .find_map(|line| line.strip_prefix("VERA:FerryDesc="))
            .unwrap();
        let glyphs: Vec<_> = ferry.chars().chain(['字']).map(|ch| (ch as u16, 16)).collect();
        let font = make_test_font(&glyphs, 4);
        for layout in [
            KeyboardLayout::new(800, 600, None),
            KeyboardLayout::responsive(1600, 1200),
            KeyboardLayout::wide(1920, 1080).unwrap(),
        ] {
            let body = layout.description;
            let rect = TextRect {
                x: body.x,
                y: body.y,
                w: body.w as u32,
                h: body.h as u32,
            };
            let scale = layout.scale.factor();
            let draw = |text, flags| {
                draw_in_rect_scaled(&font, text, rect, [1.0; 3], flags, [0.0; 2], 0.5, scale)
                    .instances
            };
            let short = draw("字", ShellAlign::NONE);
            let natural = draw("字", ShellAlign::NATURAL_WRAP);
            assert_eq!(natural[0].position, short[0].position);
            assert_eq!(natural[0].size, short[0].size);

            let long = draw("字\n字\n字\n字\n字\n字", ShellAlign::NATURAL_WRAP);
            assert_eq!(long.len(), 6);
            assert!(long.iter().all(|glyph| glyph.size == natural[0].size));
            let wrapped = draw(ferry, ShellAlign::NATURAL_WRAP);
            assert_eq!(wrapped.len(), ferry.chars().count());
            assert!(wrapped.iter().all(|glyph| glyph.size == natural[0].size));
            assert!(wrapped.last().unwrap().position[1] - wrapped[0].position[1]
                >= 4.0 * font.cell_height() * scale);
            assert!(long[5].position[1] + long[5].size[1] <= (body.y + body.h) as f32);
            assert!(body.y + body.h < layout.group.y + layout.group.h);
            assert_eq!(
                draw("字\n字\n字\n字\n字\n字\n字", ShellAlign::NATURAL_WRAP).len(),
                6
            );
        }
    }

    /// A clip at a fractional scale keeps both edges on the whole pixels its
    /// text's pixels round to, so it never reaches past the rect's right edge.
    #[test]
    fn a_clip_at_a_fractional_scale_rounds_both_edges() {
        let raster = TextRaster {
            scale: 1.5,
            ..TextRaster::NATIVE
        };
        let clip = ScissorRect::of(
            TextRect {
                x: 1,
                y: 1,
                w: 3,
                h: 3,
            },
            raster,
        );
        assert_eq!((clip.x, clip.y, clip.w, clip.h), (2, 2, 4, 4));
    }

    /// VERA's status help, the longest text a shell line holds, fits the
    /// status line's text box on one line at the tightest squeeze in every
    /// shipped language and the pseudo-language, in both font options (the
    /// Original one from retail GAME.FNT), so none loses its end.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn every_status_help_fits_the_status_line_in_every_language() {
        use crate::render::bit_font::tests::{make_original_test_font, make_vector_test_font};
        let mut fonts = vec![("Modern", make_vector_test_font())];
        if let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() {
            let fnt = crate::assets::fnt_file::FntFile::from_bytes(
                assets.get_ref("GAME.FNT").expect("retail GAME.FNT"),
            )
            .expect("parse retail GAME.FNT");
            fonts.push(("Original", make_original_test_font(&fnt)));
        }
        let window = crate::ui::shell::layout::status_line_rect(
            crate::ui::shell::geom::RectPx::new(0, 0, 303, 12),
            800,
            600,
        );
        let text_box = crate::ui::shell::layout::status_text_rect(window);
        assert_eq!((window.w, text_box.w, text_box.h), (456, 618, 21));
        // The offline /help reply goes to the tactical message list. Check
        // that wrapping preserves the whole reply within its visible rows.
        let (commands, texts): (Vec<_>, Vec<_>) =
            crate::i18n::shipped_texts(|label| label.ends_with("HELP"))
                .into_iter()
                .partition(|(_, label, _)| label == "VERA:CHEATHELP");
        assert!(!commands.is_empty());
        for (face, font) in &fonts {
            for (tag, _, text) in &commands {
                use crate::ui::messages::{MessageList, MessagePost};
                let mut list = MessageList::scenario();
                // Fresh 800×600 match with the classic sidebar.
                list.set_view(0, 0, 800 - 168);
                list.add_message(
                    &MessagePost {
                        prefix: None,
                        text,
                        rgb: [1.0; 3],
                        timeout_ms: None,
                        silent: true,
                    },
                    0,
                    &|s| font.text_width(s) as i32,
                );
                let visible: String = list
                    .messages()
                    .iter()
                    .map(|row| row.text.as_str())
                    .collect();
                assert_eq!(&visible, text, "{face} {tag} /help");
            }
        }
        assert!(texts.len() > 40 * 3, "{}", texts.len());
        let fits = |font: &BitFont, text: &str| {
            font.fitted(Fit::TIGHTEST, |font| {
                let layout = font.wrap_layout(text, text_box.w as u32);
                layout.lines.len() == 1 && !layout.split_word && layout.width <= text_box.w as u32
            })
        };
        let too_long: Vec<_> = fonts
            .iter()
            .flat_map(|(face, font)| {
                let fits = &fits;
                texts
                    .iter()
                    .filter(move |(_, _, text)| !fits(font, text))
                    .map(move |(tag, label, text)| (*face, tag, label, text))
            })
            .collect();
        assert!(too_long.is_empty(), "{too_long:#?}");
    }

    #[test]
    fn line_submissions_match_original_434cd0_for_short_static_rectangles() {
        let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/shell_text_lines.json",
        ))
        .unwrap();
        let font = make_test_font_with_cells(&[(b'A' as u16, 6)], 3, [17, 16, 0]);
        let cases = golden["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 66);
        for case in cases {
            let rect = TextRect {
                x: 11,
                y: 13,
                w: case["width"].as_u64().unwrap() as u32,
                h: case["height"].as_u64().unwrap() as u32,
            };
            let text = case["text"].as_str().unwrap();
            let plain = draw_in_rect(&font, text, rect, [1.0; 3], ShellAlign::NONE, [0.0; 2], 0.5);
            let reveal = draw_in_rect_path_a(
                &font,
                text,
                rect,
                ShellAlign::NONE,
                [0.0; 2],
                0.5,
                PathAReveal {
                    count: 0,
                    range: 8,
                    base_rgb: [255; 3],
                    highlight_rgb: [255; 3],
                },
            );
            let expected: Vec<_> = case["submissions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    [
                        p["x"].as_u64().unwrap() as f32,
                        p["y"].as_u64().unwrap() as f32,
                    ]
                })
                .collect();
            for draw in [plain, reveal] {
                let positions: Vec<_> = draw.instances.iter().map(|i| i.position).collect();
                assert_eq!(positions, expected, "{case}");
                assert_eq!(draw.scissor.h, rect.h);
            }
        }
    }

    #[test]
    fn short_native_static_keeps_first_line_and_clips_pixels_in_both_paths() {
        let font = test_font();
        let rect = TextRect {
            x: 10,
            y: 20,
            w: 100,
            h: 1,
        };
        let plain = draw_in_rect(
            &font,
            "x\nx",
            rect,
            [1.0; 3],
            ShellAlign::NONE,
            [0.0; 2],
            0.5,
        );
        let reveal = draw_in_rect_path_a(
            &font,
            "x\nx",
            rect,
            ShellAlign::NONE,
            [0.0; 2],
            0.5,
            PathAReveal {
                count: 0,
                range: 8,
                base_rgb: [255; 3],
                highlight_rgb: [255; 3],
            },
        );
        for draw in [plain, reveal] {
            assert_eq!(draw.instances.len(), 1);
            assert_eq!(draw.scissor.h, 1);
            assert!(draw.instances[0].size[1] > 1.0);
        }
    }

    fn rect_100x30() -> TextRect {
        TextRect {
            x: 0,
            y: 0,
            w: 100,
            h: 30,
        }
    }

    /// gamemd computes the v-centre offset unconditionally, so text taller
    /// than its rect overhangs upward with a negative offset and the clip rect
    /// trims it. VERA used to gate the offset on the text fitting, which
    /// pinned over-tall text to the rect top instead.
    #[test]
    fn vcenter_offset_is_negative_when_text_is_taller_than_the_rect() {
        let font = test_font();
        // Two lines measure 2 * 17 = 34 px against a 30 px rect.
        let draw = draw_in_rect(
            &font,
            "x\nx",
            TextRect {
                x: 0,
                y: 0,
                w: 100,
                h: 30,
            },
            [1.0, 1.0, 1.0],
            ShellAlign::V_CENTER,
            [0.0, 0.0],
            0.5,
        );
        // Native height admission counts cell advances independently of the
        // centering offset: 17 < 30 admits line two, then the scissor clips it.
        assert_eq!(draw.instances.len(), 2);
        assert_eq!(draw.instances[0].position[1], -2.0);
        assert_eq!(draw.instances[1].position[1], 15.0);
        assert_eq!(draw.scissor.y, 0);
        assert_eq!(draw.scissor.h, 30);
        assert_eq!(vcenter_offset(30, 34), -2.0);
        // C++ integer division truncates toward zero for negatives.
        assert_eq!(vcenter_offset(10, 13), -1.0);
        assert_eq!(vcenter_offset(40, 17), 11.0);
    }

    #[test]
    fn path_a_uses_utf16_units_for_surrogate_halves_spaces_and_tabs() {
        let font = test_font();
        let reveal = PathAReveal {
            count: 6,
            range: 8,
            base_rgb: [255, 255, 0],
            highlight_rgb: [255; 3],
        };
        // x=1 unit, 😀=2 surrogate units, space=1, tab=1, x=1. At count 6,
        // positions 1..5 are visible and position 6 is cut. The two surrogate
        // halves use the missing glyph, while space/tab emit no quads.
        let draw = draw_in_rect_path_a(
            &font,
            "x😀 \tx",
            rect_100x30(),
            ShellAlign::NONE,
            [0.0, 0.0],
            0.5,
            reveal,
        );
        assert_eq!(draw.instances.len(), 3);
    }

    /// The clip of a menu text that crashed a player's game: 699 pixels from
    /// x 339 end 238 past an 800x600 screen's right edge.
    const PAST_THE_EDGE: ScissorRect = ScissorRect {
        x: 339,
        y: 153,
        w: 699,
        h: 35,
    };

    #[test]
    fn a_clip_past_the_target_is_cut_at_its_edge() {
        let cut = |clip: ScissorRect| clip.within(800, 600).map(|c| (c.x, c.y, c.w, c.h));
        assert_eq!(cut(PAST_THE_EDGE), Some((339, 153, 461, 35)));
        let beyond = ScissorRect {
            x: 800,
            ..PAST_THE_EDGE
        };
        assert_eq!(cut(beyond), None);
    }
}
