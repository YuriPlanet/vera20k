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
use crate::render::bit_font::{BitFont, Fit, LineSpan, TextRaster};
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
        // Both edges on whole pixels, as the text's own pixels are.
        let width = (left + rect.w as f32 * raster.scale).round() - left.round();
        let height = (top + rect.h as f32 * raster.scale).round() - top.round();
        Self {
            x: left.round().max(0.0) as u32,
            y: top.round().max(0.0) as u32,
            w: width as u32,
            h: height as u32,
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

/// How far `text` squeezes to fit `native` (VERA's own; see the module doc).
fn squeeze(font: &BitFont, text: &str, native: TextRect, flags: ShellAlign) -> Fit {
    if flags.contains(ShellAlign::SINGLE_LINE) {
        font.fit_line(text, native.w)
    } else if flags.contains(ShellAlign::PANEL_FACE) {
        let face = font.fit_line(text, native.w.min(RIGHT_PANEL_FACE_W));
        font.fitted(face, |font| font.fit_box(text, native.w, native.h))
    } else {
        font.fit_box(text, native.w, native.h)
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
    mut emit: impl FnMut(&BitFont, &str, f32, f32) -> Vec<SpriteInstance>,
) -> ShellTextDraw {
    let scissor = ScissorRect::of(rect, font.raster());
    if text.is_empty() {
        return ShellTextDraw {
            instances: Vec::new(),
            scissor,
        };
    }
    let single_line = flags.contains(ShellAlign::SINGLE_LINE);
    let text = if single_line {
        text.split('\n').next().unwrap_or_default()
    } else {
        text
    };
    let native = to_native_rect(rect, scale);
    let fit = squeeze(font, text, native, flags);
    let instances = font.fitted(fit, |font| {
        // Bound the draw with the scissor, but do not wrap a caption which
        // still has to be cut off after the tightest horizontal fit.
        let wrap_w = if single_line {
            native.w.max(font.text_width(text))
        } else {
            native.w
        };
        let layout = font.wrap_layout(text, wrap_w);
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
            if line_index > 0
                && native.h != 0
                && line_index as f32 * line_advance >= native.h as f32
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
    layout_in_rect(font, text, rect, flags, scale, |font, segment, x, y| {
        font.build_text(segment, x, y, scale, depth, color, cam_offset)
    })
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
    let mut consumed = 0u32;
    layout_in_rect(font, text, rect, flags, scale, |font, segment, x, y| {
        let (instances, new_consumed) =
            font.build_text_path_a(segment, x, y, scale, depth, cam_offset, consumed, reveal);
        consumed = new_consumed;
        instances
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::render::bit_font::tests::make_test_font;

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

    /// A zoomed match lays its text out in the frame and draws it in the
    /// window: each glyph lands where the raster puts its frame position,
    /// grown by the raster's scale, and the clip moves with it.
    #[test]
    fn a_label_under_a_raster_lands_where_the_raster_puts_it() {
        let font = test_font();
        let rect = TextRect {
            x: 10,
            y: 20,
            w: 60,
            h: 17,
        };
        let draw = || {
            draw_in_rect(
                &font,
                "xa b",
                rect,
                [1.0; 3],
                ShellAlign::H_CENTER,
                [0.0; 2],
                0.5,
            )
        };
        let frame = draw();
        let raster = TextRaster {
            scale: 2.0,
            origin: [7.0, 3.0],
            camera: [0.0; 2],
        };
        let previous = font.set_raster(raster);
        let window = draw();
        font.set_raster(previous);
        assert_eq!(frame.instances.len(), 3);
        assert_eq!(window.instances.len(), 3);
        for (frame, window) in frame.instances.iter().zip(&window.instances) {
            assert_eq!(window.position, raster.point(frame.position));
            assert_eq!(window.size, frame.size.map(|length| length * 2.0));
        }
        let clip = window.scissor;
        assert_eq!((clip.x, clip.y, clip.w, clip.h), (27, 43, 120, 34));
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
        let texts = crate::i18n::shipped_texts(|label| label.ends_with("HELP"));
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

    /// VERA's own: a caption too long for its rect, as translations run, is
    /// condensed onto the lines the rect holds instead of losing its end.
    #[test]
    fn a_caption_too_long_for_its_rect_is_squeezed_instead_of_cut() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let text = "[Šîñĝļé Þļåýéŕ ~~~~]";
        let natural = font.text_width(text);
        let rect = TextRect {
            x: 0,
            y: 0,
            w: natural * 9 / 10,
            h: 17,
        };
        let wide = TextRect {
            w: natural * 2,
            ..rect
        };
        let flags = ShellAlign::H_CENTER | ShellAlign::V_CENTER;
        let draw = |rect| draw_in_rect(&font, text, rect, [1.0; 3], flags, [0.0; 2], 0.5);
        let squeezed = draw(rect);
        assert!(font.fit_box(text, rect.w, rect.h) > crate::render::bit_font::Fit::NONE);
        assert_eq!(squeezed.instances.len(), draw(wide).instances.len());
        for glyph in &squeezed.instances {
            let [left, right] = [glyph.position[0], glyph.position[0] + glyph.size[0]];
            assert!(left >= -1.0 && right <= rect.w as f32 + 1.0, "{glyph:?}");
        }
        assert_eq!(
            font.fit_box(text, wide.w, wide.h),
            crate::render::bit_font::Fit::NONE
        );
    }

    /// gamemd's layouts stay unmirrored for a right-to-left language: an
    /// Arabic caption keeps to its box's left, beside what it labels, and
    /// the lines of a longer text share the right edge where each starts.
    #[test]
    fn right_to_left_text_keeps_to_its_boxs_left() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let rect = TextRect {
            x: 10,
            y: 0,
            w: 400,
            h: 51,
        };
        let draw = |text| {
            draw_in_rect(&font, text, rect, [1.0; 3], ShellAlign::NONE, [0.0; 2], 0.5).instances
        };
        let edges = |glyphs: &[SpriteInstance]| {
            glyphs
                .iter()
                .fold([f32::MAX, f32::MIN], |[left, right], glyph| {
                    [
                        left.min(glyph.position[0]),
                        right.max(glyph.position[0] + glyph.size[0]),
                    ]
                })
        };
        let caption = edges(&draw("مرحبا بالعالم"));
        assert!(caption[0] < 13.0 && caption[1] < 200.0, "{caption:?}");
        let (first, second): (Vec<_>, Vec<_>) = draw("مرحبا\nبالعالم مرة أخرى")
            .into_iter()
            .partition(|glyph| glyph.position[1] + glyph.size[1] / 2.0 < 17.0);
        let (first, second) = (edges(&first), edges(&second));
        assert!((first[1] - second[1]).abs() <= 3.0, "{first:?} {second:?}");
        assert!(
            second[0] < 13.0 && first[0] > second[0] + 20.0,
            "{first:?} {second:?}"
        );
    }

    /// A caption that fits its SDBTNANM caption rect but not the red face
    /// squeezes onto the face; the same text in a plain rect is left as it is.
    #[test]
    fn a_button_caption_too_long_for_the_face_is_squeezed_onto_it() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let text = "[Ṁöṽîéš & Çŕéðîţš ~~~]";
        let natural = font.text_width(text);
        assert!(natural > RIGHT_PANEL_FACE_W && natural < 154, "{natural}");
        let rect = TextRect {
            x: 644,
            y: 300,
            w: 154,
            h: 41,
        };
        let face = draw_in_rect(
            &font,
            text,
            rect,
            [1.0; 3],
            ShellAlign::BUTTON_CAPTION,
            [0.0; 2],
            0.5,
        );
        let left = face
            .instances
            .iter()
            .map(|g| g.position[0])
            .fold(f32::MAX, f32::min);
        let right = face
            .instances
            .iter()
            .map(|g| g.position[0] + g.size[0])
            .fold(0.0, f32::max);
        let centre = rect.x as f32 + rect.w as f32 / 2.0;
        let half = RIGHT_PANEL_FACE_W as f32 / 2.0 + 1.0;
        assert!(
            left >= centre - half && right <= centre + half,
            "{left}..{right}"
        );
        let plain = ShellAlign::H_CENTER | ShellAlign::V_CENTER;
        assert_eq!(squeeze(&font, text, rect, plain), Fit::NONE);
        assert_eq!(
            squeeze(&font, "[Öþţîöñš ~~~~]", rect, ShellAlign::BUTTON_CAPTION),
            Fit::NONE
        );
    }

    #[test]
    fn art_caption_uses_its_own_width_without_wrapping() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let rect = TextRect {
            x: 659,
            y: 60,
            w: 114,
            h: 41,
        };
        // Find a natural caption whose exact width exceeds the old legacy cap.
        let text = (1..30)
            .flat_map(|wide| {
                (0..20).map(move |narrow| format!("{}{}", "Ṁ".repeat(wide), "î".repeat(narrow)))
            })
            .find(|text| (111..=114).contains(&font.text_width(text)))
            .expect("the fixture needs a width in the newly available range");
        assert_eq!(
            squeeze(&font, &text, rect, ShellAlign::ART_CAPTION),
            Fit::NONE
        );
        assert_ne!(
            squeeze(&font, &text, rect, ShellAlign::PANEL_TITLE),
            Fit::NONE
        );

        let long = "动画及制作人员读取已保存游戏".repeat(3);
        let draw = |text| {
            draw_in_rect(
                &font,
                text,
                rect,
                [1.0; 3],
                ShellAlign::ART_CAPTION,
                [0.0; 2],
                0.5,
            )
        };
        let one = draw(&long);
        assert!(!one.instances.is_empty());
        assert_same_quads(
            &one.instances,
            &draw(&format!("{long}\n第二行")).instances,
            "no second line",
        );
    }

    #[test]
    fn translated_column_captions_fit_the_shared_width() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let rect = TextRect {
            x: 664,
            y: 330,
            w: crate::ui::shell::geom::FAMILY_CAPTION_W as u32,
            h: 41,
        };
        let align = ShellAlign::ART_CAPTION | ShellAlign::V_CENTER;
        for text in ["动画及制作人员", "读取已保存游戏"] {
            let fitted = squeeze(&font, text, rect, align);
            assert!(font.fitted(fitted, |font| font.text_width(text)) <= rect.w);
            let actual = draw_in_rect(&font, text, rect, [1.0; 3], align, [0.0; 2], 0.5);
            assert_eq!(actual.instances.len(), text.chars().count());
            assert!(
                actual.instances.iter().all(|glyph| {
                    glyph.position[0] >= rect.x as f32
                        && glyph.position[0] + glyph.size[0] <= (rect.x + rect.w as i32) as f32
                }),
                "{text}"
            );
        }
    }

    /// A word too long for its line is squeezed before it splits; Chinese
    /// breaks between any two hanzi, so wrapping it splits nothing.
    #[test]
    fn a_word_is_squeezed_before_it_splits() {
        use crate::render::bit_font::Fit;
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let word = "Šûþéŕçåļîƒŕåĝîļîšţîç";
        let width = font.text_width(word) * 9 / 10;
        assert!(font.wrap_layout(word, width).split_word);
        let fit = font.fit_box(word, width, 17 * 3);
        assert!(fit > Fit::NONE);
        let layout = font.fitted(fit, |font| font.wrap_layout(word, width));
        assert_eq!((layout.lines.len(), layout.split_word), (1, false));
        assert_eq!(
            font.fit_box("这是一个没有空格的很长的句子", 75, 17 * 5),
            Fit::NONE
        );
    }

    #[test]
    fn line_submissions_match_original_434cd0_for_short_static_rectangles() {
        let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/shell_text_lines.json",
        ))
        .unwrap();
        let mut font = make_test_font(&[(b'A' as u16, 6)], 3);
        font.cell_height = 17;
        font.bitmap_rows = 16;
        font.char_spacing = 0;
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

    #[test]
    fn native_height_limit_counts_cell_advances_independent_of_vertical_center() {
        let font = test_font();
        let h = font.cell_height() as u32 + 1;
        for align in [ShellAlign::NONE, ShellAlign::V_CENTER] {
            let draw = draw_in_rect(
                &font,
                "x\nx\nx",
                TextRect {
                    x: 0,
                    y: 0,
                    w: 100,
                    h,
                },
                [1.0; 3],
                align,
                [0.0; 2],
                0.5,
            );
            assert_eq!(draw.instances.len(), 2);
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
    fn align_center_single_line() {
        let font = test_font();
        let draw = draw_in_rect(
            &font,
            "x",
            TextRect {
                x: 0,
                y: 0,
                w: 100,
                h: 30,
            },
            [1.0, 1.0, 1.0],
            ShellAlign::H_CENTER,
            [0.0, 0.0],
            0.5,
        );
        assert_eq!(draw.instances.len(), 1);
        // Single 'x' measured width per gamemd = 6 + 1*char_spacing = 7.
        let expected_x = ((100 - 7) / 2) as f32;
        assert!(
            (draw.instances[0].position[0] - expected_x).abs() < 0.01,
            "x = {}",
            draw.instances[0].position[0]
        );
    }

    #[test]
    fn path_a_count_one_is_hidden_and_count_two_draws_first_unit() {
        let font = test_font();
        let reveal = |count| PathAReveal {
            count,
            range: 8,
            base_rgb: [255, 255, 0],
            highlight_rgb: [255; 3],
        };
        let blank = draw_in_rect_path_a(
            &font,
            "xax",
            rect_100x30(),
            ShellAlign::NONE,
            [0.0, 0.0],
            0.5,
            reveal(1),
        );
        assert!(blank.instances.is_empty());
        let first = draw_in_rect_path_a(
            &font,
            "xax",
            rect_100x30(),
            ShellAlign::NONE,
            [0.0, 0.0],
            0.5,
            reveal(2),
        );
        assert_eq!(first.instances.len(), 1);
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

    /// The scaled entry points must not move the retail path at all: every
    /// existing caller, golden and pixel guard runs through them now.
    #[test]
    fn scale_one_reproduces_the_retail_draw_exactly() {
        let font = test_font();
        let rect = TextRect {
            x: 10,
            y: 20,
            w: 40,
            h: 30,
        };
        let reveal = || PathAReveal {
            count: 4,
            range: 8,
            base_rgb: [255, 255, 0],
            highlight_rgb: [255; 3],
        };
        for (text, flags) in [
            ("xa b\nxx", ShellAlign::NONE),
            ("xax ab", ShellAlign::H_CENTER | ShellAlign::V_CENTER),
            ("x ax", ShellAlign::H_RIGHT),
        ] {
            let plain = draw_in_rect(&font, text, rect, [1.0; 3], flags, [0.0; 2], 0.5);
            let plain_scaled =
                draw_in_rect_scaled(&font, text, rect, [1.0; 3], flags, [0.0; 2], 0.5, 1.0);
            assert_same_scissor(&plain.scissor, &plain_scaled.scissor);
            assert_same_quads(&plain.instances, &plain_scaled.instances, "plain");

            let path_a = draw_in_rect_path_a(&font, text, rect, flags, [0.0; 2], 0.5, reveal());
            let path_a_scaled =
                draw_in_rect_path_a_scaled(&font, text, rect, flags, [0.0; 2], 0.5, reveal(), 1.0);
            assert_same_scissor(&path_a.scissor, &path_a_scaled.scissor);
            assert_same_quads(&path_a.instances, &path_a_scaled.instances, "path a");
        }
    }

    /// A label in a 2x-stretched shell is the retail label with every glyph
    /// position, size and advance doubled, and the window-pixel scissor kept.
    #[test]
    fn a_stretched_label_doubles_every_glyph_and_advance() {
        let font = test_font();
        let reveal = || PathAReveal {
            count: 4,
            range: 8,
            base_rgb: [255, 255, 0],
            highlight_rgb: [255; 3],
        };
        let retail = TextRect {
            x: 10,
            y: 20,
            w: 40,
            h: 30,
        };
        let stretched = TextRect {
            x: 20,
            y: 40,
            w: 80,
            h: 60,
        };
        // The stretched rect maps back to the retail rect exactly, so the line
        // structure is identical and only the emitted quads are doubled.
        for (text, flags) in [("xab", ShellAlign::NONE), ("xa b", ShellAlign::H_CENTER)] {
            let plain = draw_in_rect(&font, text, retail, [1.0; 3], flags, [0.0; 2], 0.5);
            let doubled =
                draw_in_rect_scaled(&font, text, stretched, [1.0; 3], flags, [0.0; 2], 0.5, 2.0);
            assert_eq!(
                plain.instances.len(),
                doubled.instances.len(),
                "plain count"
            );
            assert!(plain.instances.len() >= 2, "the test needs an advance");
            for (one, two) in plain.instances.iter().zip(&doubled.instances) {
                assert_eq!([two.position[0] / 2.0, two.position[1] / 2.0], one.position);
                assert_eq!([two.size[0] / 2.0, two.size[1] / 2.0], one.size);
                assert_eq!(two.uv_origin, one.uv_origin);
                assert_eq!(two.uv_size, one.uv_size);
            }
            assert_eq!(doubled.scissor.x, stretched.x as u32);
            assert_eq!(doubled.scissor.y, stretched.y as u32);
            assert_eq!(doubled.scissor.w, stretched.w);
            assert_eq!(doubled.scissor.h, stretched.h);

            let path_a = draw_in_rect_path_a(&font, text, retail, flags, [0.0; 2], 0.5, reveal());
            let path_a_doubled = draw_in_rect_path_a_scaled(
                &font,
                text,
                stretched,
                flags,
                [0.0; 2],
                0.5,
                reveal(),
                2.0,
            );
            assert_eq!(
                path_a.instances.len(),
                path_a_doubled.instances.len(),
                "path a count"
            );
            for (one, two) in path_a.instances.iter().zip(&path_a_doubled.instances) {
                assert_eq!([two.position[0] / 2.0, two.position[1] / 2.0], one.position);
                assert_eq!([two.size[0] / 2.0, two.size[1] / 2.0], one.size);
            }
        }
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

    /// wgpu refuses a scissor that leaves its target, which the game treats
    /// as fatal: the text draws what of it is on the screen instead.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn a_text_past_the_target_draws_its_on_screen_part() {
        use crate::render::batch::DepthAxis;
        use crate::render::terrain_draw_gpu_tests::Gpu;
        use wgpu::util::DeviceExt;
        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = Gpu::new();
        let (device, queue) = (&gpu.device, &gpu.queue);
        let batch = BatchRenderer::new_with_device(device, queue, FORMAT);
        batch.update_camera_on_queue(queue, 800.0, 600.0, 0.0, 0.0, 1.0, DepthAxis::NONE);
        let white = batch.create_texture_on_device(device, queue, &[255; 4], 1, 1, None);
        // A white square inside the clip, by the screen's right edge.
        let square = SpriteInstance {
            position: [780.0, 160.0],
            size: [10.0, 10.0],
            uv_size: [1.0, 1.0],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        };
        let text = ShellTextDraw {
            instances: vec![square],
            scissor: PAST_THE_EDGE,
        };
        let buffers = [Some((
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(&square),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            1,
        ))];
        let color = gpu.target([800, 600], FORMAT);
        let depth = gpu.target([800, 600], wgpu::TextureFormat::Depth32Float);
        let (color_view, depth_view) = (
            color.create_view(&Default::default()),
            depth.create_view(&Default::default()),
        );
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let texts = std::slice::from_ref(&text);
        draw_clipped(&mut pass, &batch, &white, texts, &buffers, (800, 600));
        drop(pass);
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            device,
            &mut encoder,
            &color,
            FORMAT,
            800,
            600,
        )
        .unwrap();
        let submission = queue.submit([encoder.finish()]);
        let error = crate::render::gpu::block_on(validation.pop());
        assert!(error.is_none(), "{error:?}");
        let pixels = readback
            .finish(device, submission, std::time::Duration::from_secs(20))
            .unwrap();
        assert_eq!(&pixels[(165 * 800 + 785) * 4..][..4], [255; 4]);
    }

    fn assert_same_scissor(one: &ScissorRect, two: &ScissorRect) {
        assert_eq!((one.x, one.y, one.w, one.h), (two.x, two.y, two.w, two.h));
    }

    fn assert_same_quads(one: &[SpriteInstance], two: &[SpriteInstance], what: &str) {
        assert_eq!(one.len(), two.len(), "{what} instance count");
        for (a, b) in one.iter().zip(two) {
            assert_eq!(a.position, b.position, "{what} position");
            assert_eq!(a.size, b.size, "{what} size");
            assert_eq!(a.uv_origin, b.uv_origin, "{what} uv origin");
            assert_eq!(a.uv_size, b.uv_size, "{what} uv size");
        }
    }
}
