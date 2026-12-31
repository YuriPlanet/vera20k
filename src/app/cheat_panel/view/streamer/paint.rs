//! Drawing primitives used only by the desktop tool window.
use super::{BitFont, Button, Layout, PanelRect, Streamer, Target};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::TextWeight;
use crate::render::shell_paint::quad;

pub(super) type Color = u32;
pub(super) const SURFACE: Color = 0x1d1f22;
pub(super) const PANEL: Color = 0x282a2e;
pub(super) const WELL: Color = 0x212327;
pub(super) const CONTROL: Color = 0x383b41;
pub(super) const HOVER: Color = 0x41454c;
pub(super) const BORDER: Color = 0x4b4e55;
pub(super) const RULE: Color = 0x36393f;
pub(super) const INK: Color = 0xf0f2f5;
pub(super) const BODY: Color = 0xd5d9de;
pub(super) const MUTED: Color = 0xb4bac3;
pub(super) const DIM: Color = 0x8e96a0;
pub(super) const GOLD: Color = 0xe7c578;
pub(super) const GOOD: Color = 0x78d5a6;
pub(super) const RED: Color = 0xff9999;

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub accent: Color,
    pub highlight: Color,
    pub selected: Color,
}

impl Theme {
    pub fn for_side(side: super::CheatPanelTheme) -> Self {
        use super::CheatPanelTheme::*;
        let (accent, highlight, selected) = match side {
            Allied => (0x82b7e3, 0xafd7f8, 0x324657),
            Soviet => (0xe49291, 0xf9b7b4, 0x523738),
            Yuri => (0xbda0e6, 0xd7c0f9, 0x453954),
        };
        Self {
            accent,
            highlight,
            selected,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Standard,
    Primary,
    Danger,
    Disabled,
}

fn tint(color: Color) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.)
}

// The editor only appends at the end. Scroll to that end while typing, so
// an ellipsis never hides the character the streamer just entered.
fn input_tail<'a>(font: &BitFont, value: &'a str, width: u32) -> &'a str {
    if font.text_width(value) <= width {
        return value;
    }
    let offsets: Vec<_> = value.char_indices().map(|(i, _)| i).collect();
    let first = offsets.partition_point(|&i| font.text_width(&value[i..]) > width);
    &value[offsets.get(first).copied().unwrap_or(value.len())..]
}

fn caret_offset(font: &BitFont, text: &str) -> f32 {
    // The insertion end of a shaped right-to-left line is its left edge.
    if font
        .wrap_layout(text, 0)
        .lines
        .first()
        .is_some_and(|line| line.rtl)
    {
        -1.
    } else {
        font.text_width(text) as f32
    }
}

pub(super) struct Canvas<'a> {
    pub ui: Layout,
    pub font: &'a BitFont,
    pub model: &'a Streamer,
    pub theme: Theme,
    pub shapes: Vec<SpriteInstance>,
    pub glyphs: Vec<SpriteInstance>,
}

impl Canvas<'_> {
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> PanelRect {
        self.ui.rect(x, y, w, h)
    }

    pub fn square(&self, x: f32, y: f32, side: f32) -> PanelRect {
        let mut r = self.rect(x, y, side, side);
        r.w = r.h;
        r
    }

    pub fn fill(&mut self, r: PanelRect, color: Color) {
        let x = r.x.round();
        let y = r.y.round();
        let w = r.right().round() - x;
        let h = r.bottom().round() - y;
        if w > 0. && h > 0. {
            self.shapes.push(quad(
                [x, y],
                [w, h],
                ([0.; 2], [1.; 2]),
                tint(color),
                1.,
                0.,
            ));
        }
    }

    pub fn rounded(&mut self, r: PanelRect, radius: f32, color: Color) {
        let x = r.x.round();
        let y = r.y.round();
        let w = r.right().round() - x;
        let h = r.bottom().round() - y;
        let radius = (radius * self.ui.scale).min(w.min(h) * 0.5).max(0.);
        let rows = radius.floor();
        self.fill(PanelRect::new(x, y + rows, w, h - 2. * rows), color);
        // Only the two edge pixels of each curved scanline need partial coverage.
        for i in 0..rows as usize {
            let d = radius - i as f32 - 0.5;
            let inset = radius - (radius * radius - d * d).sqrt();
            let dx = inset.ceil();
            for top in [y + i as f32, y + h - 1. - i as f32] {
                self.fill(PanelRect::new(x + dx, top, w - 2. * dx, 1.), color);
                if dx > inset {
                    for left in [x + dx - 1., x + w - dx] {
                        self.shapes.push(quad(
                            [left, top],
                            [1.; 2],
                            ([0.; 2], [1.; 2]),
                            tint(color),
                            dx - inset,
                            0.,
                        ));
                    }
                }
            }
        }
    }

    pub fn frame(&mut self, r: PanelRect, edge: Color, fill: Color) {
        let line = self.ui.scale.round().max(1.);
        self.fill(r, edge);
        self.fill(r.inset(line, line), fill);
    }

    pub fn label(
        &mut self,
        r: PanelRect,
        text: &str,
        color: Color,
        px: f32,
        bold: bool,
        center: bool,
    ) {
        if text.is_empty() || r.w <= 2. {
            return;
        }
        let font = self.font;
        let scale = self.ui.scale * px / 12.6;
        let max_width = ((r.w / scale).floor() as u32).max(1);
        let weight = if bold {
            TextWeight::Bold
        } else {
            TextWeight::Regular
        };
        let fit = font.fit_line_weighted(text, max_width, weight);
        font.fitted(fit, |font| {
            let ellipsis;
            let (text, weight) = if font.text_width_weighted(text, weight) > max_width {
                ellipsis = font.truncate_with_ellipsis(text, max_width, "...");
                (ellipsis.as_str(), TextWeight::Regular)
            } else {
                (text, weight)
            };
            let width = font.text_width_weighted(text, weight) as f32 * scale;
            let x = if center {
                r.x + (r.w - width).max(0.) * 0.5
            } else {
                r.x
            };
            let y = r.y + (r.h - font.cell_height() * scale) * 0.5;
            self.glyphs.extend(font.build_text_weighted(
                text,
                [x.round(), y.round()],
                scale,
                0.,
                tint(color),
                [0.; 2],
                weight,
            ));
        });
    }

    pub fn text(&mut self, r: PanelRect, text: &str, color: Color) {
        self.label(r, text, color, 13., false, false);
    }

    pub fn field_text(&mut self, r: PanelRect, value: &str, hint: &str, focused: bool) {
        let s = self.ui.scale;
        let inner = r.inset(8. * s, 0.);
        let text = if focused {
            input_tail(self.font, value, (inner.w / s).floor() as u32)
        } else {
            value
        };
        if value.is_empty() {
            self.label(inner, hint, DIM, 12.6, false, false);
        } else {
            self.label(inner, text, INK, 12.6, false, false);
        }
        if focused {
            let dx = caret_offset(self.font, text) * s;
            self.fill(
                PanelRect::new(inner.x + dx, r.y + 5. * s, s.max(1.), 17. * s),
                INK,
            );
            self.fill(
                PanelRect::new(r.x + 2. * s, r.bottom() - 2. * s, r.w - 4. * s, 2. * s),
                self.theme.accent,
            );
        }
    }

    pub fn hovered(&self, b: Button) -> bool {
        self.model.dashboard.hovered == Some(Target::Button(b))
    }

    pub fn pressed(&self, b: Button) -> bool {
        self.hovered(b) && self.model.dashboard.pressed == Some(Target::Button(b))
    }

    pub fn button(&mut self, b: Button, caption: &str, tone: Tone) {
        let r = self.ui.button(b);
        let press = self.pressed(b);
        let hover = self.hovered(b);
        let t = self.theme;
        let (edge, bg, fg) = match tone {
            Tone::Primary if press => (t.accent, t.selected, t.highlight),
            Tone::Primary => (
                t.accent,
                if hover { t.highlight } else { t.accent },
                SURFACE,
            ),
            Tone::Disabled => (BORDER, 0x303237, DIM),
            Tone::Danger => (
                if hover { RED } else { 0x755154 },
                if press {
                    0x623b3e
                } else if hover {
                    0x523537
                } else {
                    0x3b2e32
                },
                RED,
            ),
            Tone::Standard => (
                if hover { t.accent } else { 0x60646b },
                if press {
                    t.selected
                } else if hover {
                    HOVER
                } else {
                    CONTROL
                },
                INK,
            ),
        };
        let s = self.ui.scale;
        let line = s.round().max(1.);
        self.rounded(r, 3., edge);
        self.rounded(r.inset(line, line), 2., bg);
        self.label(
            r.inset(6. * s, 0.),
            caption,
            fg,
            12.6,
            tone == Tone::Primary,
            true,
        );
    }

    // Small symbols stay in the same pixel grid as the control borders.
    pub fn icon(&mut self, center: [f32; 2], rows: &[&str], step: f32, color: Color) {
        let step = step * self.ui.scale;
        let x = center[0] - rows[0].len() as f32 * step * 0.5;
        let y = center[1] - rows.len() as f32 * step * 0.5;
        for (row, pattern) in rows.iter().enumerate() {
            let mut begin = None;
            for (col, pixel) in pattern.bytes().chain([b' ']).enumerate() {
                if pixel == b'#' {
                    begin.get_or_insert(col);
                } else if let Some(left) = begin.take() {
                    self.fill(
                        PanelRect::new(
                            x + left as f32 * step,
                            y + row as f32 * step,
                            (col - left) as f32 * step,
                            step,
                        ),
                        color,
                    );
                }
            }
        }
    }

    pub fn wing(&mut self, x: f32, y: f32) {
        self.icon(
            [x, y],
            &[
                "           #           ",
                "          ###          ",
                "#######   ###   #######",
                " ####  #########  #### ",
                "   ###  #######  ###   ",
                "    ###  #####  ###    ",
                "      #  #####  #      ",
                "        ### ###        ",
                "        #     #        ",
            ],
            1.3,
            GOLD,
        );
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn viewer_gifts_focused_input_keeps_the_newest_text_and_caret_in_view() {
        let mut font = crate::render::bit_font::tests::make_vector_test_font();
        font.set_noto(true);
        for value in [
            "Rose",
            "♥ A long gift name with a number 12345",
            "给我的朋友一份非常特别的礼物 168",
        ] {
            assert_eq!(input_tail(&font, value, 1000), value);
            let tail = input_tail(&font, value, 80);
            assert!(value.ends_with(tail) && !tail.is_empty());
            assert!(font.text_width(tail) <= 80);
            if value.len() > 10 {
                assert!(tail.len() < value.len());
            }
        }
        assert_eq!(input_tail(&font, "Gift", 0), "");
        assert_eq!(caret_offset(&font, ""), 0.);
        assert_eq!(caret_offset(&font, "Rose"), font.text_width("Rose") as f32);
        assert!(caret_offset(&font, "هدية") < 0.);
    }
}
