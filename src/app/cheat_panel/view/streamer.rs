//! The streamer's desktop window has a separate theme and font. Only the
//! viewer instructions and successful deliveries use the in-game HUD.
mod paint;

use super::{BitFont, CheatPanelData, CheatPanelState, CheatPanelTheme, PanelRect, tr, tr_fill};
use crate::app::cheat_panel::streamer::{
    Button, CONTENT, Effect, Field, Guide, Layout, Mode, Page, Streamer, Target,
};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::render::batch::BatchTexture;
use paint::*;

pub fn dashboard_draws<'a>(
    font: &'a BitFont,
    panel: &CheatPanelState,
    fill: &'a BatchTexture,
    size: (u32, u32),
) -> [TexturedDraw<'a>; 2] {
    let state = &panel.data;
    let mut canvas = Canvas {
        ui: Layout::new(size, &state.streamer),
        font,
        model: &state.streamer,
        theme: Theme::for_side(state.snapshot.theme),
        shapes: Vec::with_capacity(640),
        glyphs: Vec::with_capacity(512),
    };
    canvas.fill(
        PanelRect::new(0., 0., size.0 as f32, size.1 as f32),
        SURFACE,
    );
    canvas.tabs();
    canvas.connection();
    match state.streamer.page {
        Page::Play => canvas.play(),
        Page::Editor => canvas.editor(state),
        Page::Activity => canvas.activity(),
    }
    canvas.footer(size.0 as f32);
    [
        TexturedDraw {
            texture: fill,
            instances: canvas.shapes,
        },
        TexturedDraw {
            texture: font.atlas(),
            instances: canvas.glyphs,
        },
    ]
}

fn player_color([r, g, b]: [u8; 3]) -> Color {
    u32::from_be_bytes([0, r, g, b])
}

impl Canvas<'_> {
    fn tabs(&mut self) {
        let s = self.ui.scale;
        let line = s.round().max(1.);
        let t = self.theme;
        let model = self.model;
        // The system title bar identifies this window. Keep the tab strip for
        // navigation and the status of the stream, independent of the link.
        let page = self.rect(-11., -12., CONTENT + 22., 451. + self.ui.extra_height);
        self.frame(page, BORDER, PANEL);
        for (page, key) in [
            (Page::Play, "VERA:StreamPlay"),
            (Page::Editor, "VERA:StreamCustomize"),
            (Page::Activity, "VERA:StreamActivity"),
        ] {
            let b = Button::Tab(page);
            let mut tab = self.ui.button(b);
            let active = page == model.page;
            if active {
                self.frame(tab, BORDER, PANEL);
                self.fill(PanelRect::new(tab.x, tab.y, tab.w, 2. * s), t.accent);
                self.fill(
                    PanelRect::new(tab.x + line, tab.bottom() - line, tab.w - 2. * line, line),
                    PANEL,
                );
            } else {
                tab.y += 3. * s;
                tab.h -= 3. * s;
                self.frame(
                    tab,
                    BORDER,
                    if self.pressed(b) {
                        t.selected
                    } else if self.hovered(b) {
                        HOVER
                    } else {
                        0x303237
                    },
                );
            }
            self.label(
                tab.inset(5. * s, 0.),
                &tr(key),
                if active { t.highlight } else { INK },
                12.8,
                active,
                true,
            );
        }
        let (key, dot, ink) = if !model.live || model.starting {
            ("VERA:StreamStandby", DIM, MUTED)
        } else if model.active() {
            ("VERA:StreamActive", GOOD, GOOD)
        } else {
            ("VERA:StreamPaused", GOLD, GOLD)
        };
        let status = tr(key);
        let width =
            ((self.font.text_width(&status) as f32 + 5.) * s / self.ui.column_scale).min(121.);
        self.rounded(self.square(390. - width, -29., 8.), 4., dot);
        self.label(
            self.rect(CONTENT - width, -39., width, 28.),
            &status,
            ink,
            12.6,
            false,
            false,
        );
    }

    fn connection(&mut self) {
        let model = self.model;
        if model.page == Page::Editor {
            self.label(
                self.rect(0., 0., 109., 27.),
                &tr("VERA:StreamResult"),
                INK,
                14.,
                true,
                false,
            );
            self.stepper(Button::Effect, &model.edit.effect.label(), None);
        } else {
            let (state, dot, color) = if model.connected {
                ("VERA:StreamConnected", GOOD, GOOD)
            } else if model.offline {
                ("VERA:StreamOffline", DIM, MUTED)
            } else {
                ("VERA:StreamLooking", GOLD, GOLD)
            };
            self.label(
                self.rect(0., 0., 72., 27.),
                "TikFinity",
                INK,
                14.,
                true,
                false,
            );
            self.rounded(self.square(75., 10., 8.), 4., dot);
            self.text(
                self.rect(90., 0., if model.live { 115. } else { 205. }, 27.),
                &tr(state),
                color,
            );
            for (b, key, tone) in [
                (
                    Button::Connect,
                    if model.offline {
                        "VERA:StreamConnect"
                    } else {
                        "VERA:StreamRetry"
                    },
                    Tone::Standard,
                ),
                (Button::Disconnect, "VERA:StreamDisconnect", Tone::Standard),
                (Button::Pause, "VERA:StreamPause", Tone::Standard),
                (Button::Resume, "VERA:StreamResume", Tone::Primary),
                (Button::Stop, "VERA:StreamStop", Tone::Danger),
            ] {
                if model.visible(b) {
                    self.button(b, &tr(key), tone);
                }
            }
        }
        let paused = model.game_paused && model.connected && model.page != Page::Editor;
        let hint = if paused {
            tr("VERA:StreamGamePaused")
        } else if !model.message.is_empty() && (!model.live || model.page != Page::Play) {
            model.message.clone()
        } else if model.page == Page::Editor {
            model
                .last_gift
                .as_ref()
                .map(|gift| tr_fill("VERA:StreamLast", &[("gift", gift)]))
                .unwrap_or_else(|| tr("VERA:StreamEditHint"))
        } else if model.guide.preview {
            format!(
                "{}    {} / {}",
                tr("VERA:StreamPreview"),
                model.guide.index + 1,
                model.guide.lines.len()
            )
        } else if !model.connected {
            tr(if model.offline {
                "VERA:StreamOfflineHint"
            } else {
                "VERA:StreamAutoHint"
            })
        } else if !model.live && model.page == Page::Activity {
            model.mode.title()
        } else if !model.live {
            tr("VERA:StreamCheckLive")
        } else if model.queued() > 0 {
            tr_fill("VERA:StreamQueue", &[("n", &model.queued())])
        } else if !model.message.is_empty() {
            model.message.clone()
        } else if let Some(gift) = &model.last_gift {
            tr_fill("VERA:StreamLast", &[("gift", gift)])
        } else if model.paused || model.starting {
            model.mode.title()
        } else {
            tr("VERA:StreamWaiting")
        };
        let mut end = CONTENT;
        if model.visible(Button::UseLast) {
            self.button(Button::UseLast, &tr("VERA:StreamUseLast"), Tone::Standard);
            end = 295.;
        }
        if model.dropped > 0 {
            self.label(
                self.rect(end - 112., 29., 112., 23.),
                &tr_fill("VERA:StreamDropped", &[("n", &model.dropped)]),
                RED,
                12.3,
                true,
                true,
            );
            end -= 116.;
        }
        self.label(
            self.rect(0., 29., end, 23.),
            &hint,
            if paused {
                GOLD
            } else if model.message.is_empty() {
                MUTED
            } else {
                self.theme.accent
            },
            12.6,
            false,
            false,
        );
    }

    fn footer(&mut self, width: f32) {
        let s = self.ui.scale;
        let row = self.ui.below_list(0., 466., CONTENT, 28.);
        self.fill(PanelRect::new(0., row.y, width, row.h), 0x191b1e);
        self.wing(row.x + 8. * s, row.y + 14. * s);
        self.label(
            self.ui.below_list(36., 466., CONTENT - 36., 28.),
            &tr("VERA:StreamCapture"),
            BODY,
            12.2,
            false,
            false,
        );
        if let Some((key, _)) = self.model.dashboard.feedback {
            self.label(
                self.ui.below_list(0., 440., CONTENT, 25.),
                &tr(key),
                self.theme.highlight,
                12.5,
                true,
                true,
            );
            return;
        }
        for (x, key, command) in [
            (0., "Ctrl+Alt+V", "VERA:ViewerGifts"),
            (
                215.,
                "Ctrl+Alt+P",
                if self.model.paused {
                    "VERA:StreamResume"
                } else {
                    "VERA:StreamPause"
                },
            ),
        ] {
            self.label(
                self.ui.below_list(x, 440., 75., 25.),
                key,
                BODY,
                11.6,
                true,
                false,
            );
            self.label(
                self.ui
                    .below_list(x + 74., 440., if x == 0. { 135. } else { 115. }, 25.),
                &tr(command),
                MUTED,
                11.8,
                false,
                false,
            );
        }
    }

    fn replay_note(&mut self) {
        let badge = self.square(0., 371. + self.ui.extra_height, 15.);
        self.rounded(badge, 7.5, MUTED);
        self.label(badge, "i", PANEL, 11., true, true);
        self.label(
            self.ui.below_list(21., 365., CONTENT - 21., 27.),
            &tr("VERA:StreamReplay"),
            MUTED,
            12.3,
            false,
            false,
        );
    }

    fn play(&mut self) {
        let m = self.model;
        let s = self.ui.scale;
        let t = self.theme;
        let title = tr("VERA:StreamPresets");
        let title_width = ((self.font.text_width(&title) as f32 + 9.) * s / self.ui.column_scale)
            .min(CONTENT - 32.);
        self.frame(self.rect(0., 61., CONTENT, 114.), BORDER, PANEL);
        self.fill(self.rect(9., 53., title_width + 10., 16.), PANEL);
        self.label(
            self.rect(14., 51., title_width, 20.),
            &title,
            BODY,
            12.6,
            true,
            false,
        );
        for mode in Mode::ALL {
            let b = Button::Mode(mode);
            let r = self.ui.button(b);
            let selected = mode == m.mode;
            let hover = self.hovered(b) && !m.live;
            let at = |x: f32, y: f32, w: f32, h: f32| {
                PanelRect::new(r.x + x * s, r.y + y * s, w * s, h * s)
            };
            if selected || hover {
                self.fill(
                    r,
                    if selected || self.pressed(b) {
                        t.selected
                    } else {
                        CONTROL
                    },
                );
            }
            self.rounded(
                at(8., 6., 13., 13.),
                6.5,
                if selected || hover { t.accent } else { DIM },
            );
            self.rounded(at(9., 7., 11., 11.), 5.5, PANEL);
            if selected {
                self.rounded(at(11., 9., 7., 7.), 3.5, t.accent);
            }
            self.label(
                PanelRect::new(r.x + 30. * s, r.y, 146. * self.ui.column_scale, r.h),
                &mode.title(),
                if selected { t.highlight } else { INK },
                12.9,
                selected,
                false,
            );
            self.label(
                PanelRect::new(
                    r.x + 183. * self.ui.column_scale,
                    r.y,
                    205. * self.ui.column_scale,
                    r.h,
                ),
                &mode.description(),
                MUTED,
                12.4,
                false,
                false,
            );
        }
        let toggle = self.ui.button(Button::Guide);
        let check = self.square(0., 190., 14.);
        self.rounded(
            check,
            1.,
            if !m.guide.hidden || self.hovered(Button::Guide) {
                t.accent
            } else {
                DIM
            },
        );
        if !m.guide.hidden {
            self.icon(
                [check.x + 7. * s, check.y + 7. * s],
                &[
                    "       ##",
                    "      ## ",
                    "     ##  ",
                    "##  ##   ",
                    " ####    ",
                    "  ##     ",
                ],
                1.2,
                PANEL,
            );
        } else {
            self.rounded(check.inset(s, s), 0., PANEL);
        }
        let mut caption = tr("VERA:StreamGuide");
        if m.guide.lines.len() > Guide::ROWS {
            let page = 1 + m.guide.index / Guide::ROWS;
            let pages = m.guide.lines.len().div_ceil(Guide::ROWS);
            caption.push_str(&format!("    {page} / {pages}"));
        }
        self.label(
            PanelRect::new(toggle.x + 21. * s, toggle.y, toggle.w - 21. * s, toggle.h),
            &caption,
            INK,
            13.,
            false,
            false,
        );
        for d in [-1, 1] {
            if m.visible(Button::GuidePage(d)) {
                self.arrow(Button::GuidePage(d), d);
            }
        }
        if m.visible(Button::CopyGuide) {
            self.button(
                Button::CopyGuide,
                &tr("VERA:StreamCopyGuide"),
                Tone::Standard,
            );
        }
        self.rules();
        self.replay_note();
        if m.live {
            let text = if m.starting {
                tr("VERA:StreamStandby")
            } else if !m.active() {
                tr("VERA:StreamPaused")
            } else if m.mode == Mode::Audience {
                m.audience.score()
            } else {
                m.mode.title()
            };
            let r = self.ui.below_list(0., 397., CONTENT, 30.);
            self.rounded(r, 1., if m.active() { 0x263e35 } else { 0x443b2b });
            self.label(
                r.inset(8. * s, 0.),
                &text,
                if m.active() { GOOD } else { GOLD },
                13.,
                true,
                true,
            );
        } else {
            self.button(
                Button::Preview,
                &tr(if m.guide.preview {
                    "VERA:StreamEndPreview"
                } else {
                    "VERA:StreamPreview"
                }),
                if m.visible(Button::Preview) {
                    Tone::Standard
                } else {
                    Tone::Disabled
                },
            );
            self.button(
                Button::Start,
                &tr("VERA:StreamStartLive"),
                if m.visible(Button::Start) {
                    Tone::Primary
                } else {
                    Tone::Disabled
                },
            );
        }
    }

    fn table(&mut self, y: f32, h: f32, headings: &[(f32, f32, &str)]) {
        self.frame(
            self.rect(0., y, CONTENT, h + self.ui.extra_height),
            BORDER,
            WELL,
        );
        self.fill(self.rect(1., y + 1., CONTENT - 2., 22.), CONTROL);
        self.fill(self.rect(1., y + 23., CONTENT - 2., 1.), BORDER);
        for (i, &(x, w, key)) in headings.iter().enumerate() {
            if i > 0 {
                self.fill(self.rect(x - 8., y + 1., 1., 22.), BORDER);
            }
            self.label(
                self.rect(x, y + 1., w, 22.),
                &tr(key),
                BODY,
                12.3,
                true,
                false,
            );
        }
    }

    fn rules(&mut self) {
        let m = self.model;
        let lines = &m.guide.lines;
        self.table(
            218.,
            141.,
            &[
                (9., 95., "VERA:StreamGiftShort"),
                (117., 157., "VERA:StreamResult"),
                (289., 108., "VERA:StreamPlayer"),
            ],
        );
        if lines.is_empty() {
            self.text(
                self.rect(10., 242., CONTENT - 20., 116. + self.ui.extra_height),
                &m.blocked_reason()
                    .unwrap_or_else(|| tr("VERA:StreamNoRules")),
                MUTED,
            );
            return;
        }
        let page = Guide::ROWS;
        let start = m.guide.index / page * page;
        let count = page.min(lines.len());
        let height = ((116. + self.ui.extra_height) / count as f32).min(44.);
        for (i, line) in lines.iter().skip(start).take(page).enumerate() {
            let y = 242. + i as f32 * height;
            let selected = m.guide_visible() && start + i == m.guide.index;
            if selected {
                self.fill(self.rect(1., y, CONTENT - 2., height), self.theme.selected);
                self.fill(self.rect(1., y, 3., height), self.theme.accent);
            }
            if i > 0 {
                self.fill(self.rect(1., y, CONTENT - 2., 1.), RULE);
            }
            if line.recipient.is_empty() {
                self.label(
                    self.rect(9., y, CONTENT - 18., height),
                    &line.gift,
                    self.theme.accent,
                    12.6,
                    true,
                    false,
                );
                continue;
            }
            self.label(
                self.rect(9., y, 95., height),
                &line.gift,
                INK,
                13.,
                selected,
                false,
            );
            self.text(self.rect(117., y, 158., height), &line.result, BODY);
            let x = if let Some(color) = line.color {
                self.rounded(
                    self.square(289., y + (height - 9.) / 2., 9.),
                    2.,
                    player_color(color),
                );
                304.
            } else {
                289.
            };
            self.text(self.rect(x, y, 397. - x, height), &line.recipient, BODY);
        }
    }

    fn arrow(&mut self, b: Button, d: i8) {
        let r = self.ui.button(b);
        self.button(b, "", Tone::Standard);
        let glyph: &[&str] = match b {
            Button::Scroll(_) if d < 0 => &["   ##   ", "  ####  ", " ##  ## ", "##    ##"],
            Button::Scroll(_) => &["##    ##", " ##  ## ", "  ####  ", "   ##   "],
            _ if d < 0 => &[
                "   ##", "  ## ", " ##  ", "##   ", " ##  ", "  ## ", "   ##",
            ],
            _ => &[
                "##   ", " ##  ", "  ## ", "   ##", "  ## ", " ##  ", "##   ",
            ],
        };
        self.icon([r.x + r.w / 2., r.y + r.h / 2.], glyph, 1.2, BODY);
    }

    fn stepper(&mut self, b: fn(i8) -> Button, text: &str, color: Option<[u8; 3]>) {
        let s = self.ui.scale;
        let left = self.ui.button(b(-1));
        let right = self.ui.button(b(1));
        let mut middle = PanelRect::new(left.right(), left.y, right.x - left.right(), left.h);
        self.frame(middle.inset(-3. * s, 0.), BORDER, WELL);
        for d in [-1, 1] {
            self.arrow(b(d), d);
        }
        if let Some(color) = color {
            self.rounded(
                PanelRect::new(middle.x + 9. * s, middle.y + 9. * s, 9. * s, 9. * s),
                2.,
                player_color(color),
            );
            middle.x += 18. * s;
            middle.w -= 18. * s;
        }
        self.label(middle.inset(5. * s, 0.), text, INK, 13., false, true);
    }

    fn editor(&mut self, state: &CheatPanelData) {
        let m = self.model;
        let edit = &m.edit;
        let houses = &state.snapshot.houses;
        let s = self.ui.scale;
        self.table(
            60.,
            133.,
            &[
                (8., 76., "VERA:StreamGiftShort"),
                (97., 108., "VERA:StreamResult"),
                (218., 78., "VERA:StreamPlayer"),
                (308., 89., "VERA:StreamLocation"),
            ],
        );
        let h = self.ui.editor_row_height();
        for slot in 0..self.ui.row_count {
            let i = m.first + slot;
            let Some(p) = m.rows.get(i) else { break };
            let row = self.ui.button(Button::Row(i));
            let y = 84. + slot as f32 * h;
            if m.selected == Some(i) {
                self.fill(row, self.theme.selected);
                self.fill(self.rect(1., y, 3., h), self.theme.accent);
            } else if self.hovered(Button::Row(i)) {
                self.fill(row, CONTROL);
            }
            if slot > 0 {
                self.fill(PanelRect::new(row.x, row.y, row.w, s), RULE);
            }
            self.text(self.rect(8., y, 79., h), &p.gift, INK);
            self.text(
                self.rect(97., y, 111., h),
                &p.result_label(&state.catalog),
                BODY,
            );
            if let Some(house) = m.player(p.player, houses) {
                self.rounded(
                    self.square(218., y + (h - 9.) * 0.5, 9.),
                    2.,
                    player_color(house.color_rgb),
                );
                self.text(
                    self.rect(231., y, 67., h),
                    &Streamer::seat_label(p.player),
                    BODY,
                );
            } else {
                self.text(self.rect(218., y, 80., h), &tr("VERA:StreamMissing"), RED);
            }
            if p.effect != Effect::Credits {
                let width = if m.visible(Button::Scroll(1)) {
                    69.
                } else {
                    89.
                };
                self.text(self.rect(308., y, width, h), &m.location(p.waypoint), BODY);
            }
        }
        if m.rows.is_empty() {
            self.label(
                self.rect(8., 84., CONTENT - 16., 108. + self.ui.extra_height),
                &tr("VERA:StreamEmpty"),
                MUTED,
                13.,
                false,
                true,
            );
        }
        for d in [-1, 1] {
            if m.visible(Button::Scroll(d)) {
                self.arrow(Button::Scroll(d), d);
            }
        }
        for (b, key) in [
            (Button::New, "VERA:StreamNew"),
            (Button::Copy, "VERA:StreamCopy"),
            (Button::Paste, "VERA:StreamPaste"),
            (
                Button::Delete,
                if m.confirm_delete {
                    "VERA:StreamDeleteNow"
                } else {
                    "VERA:StreamDelete"
                },
            ),
        ] {
            self.button(
                b,
                &tr(key),
                if b == Button::Delete {
                    Tone::Danger
                } else {
                    Tone::Standard
                },
            );
        }
        for (field, value, hint) in [
            (Field::Gift, &edit.gift, "Rose"),
            (Field::Unit, &edit.unit, "E1"),
            (
                Field::Count,
                &edit.count,
                if edit.effect == Effect::Credits {
                    "1–5000"
                } else {
                    "1–50"
                },
            ),
        ] {
            if !edit.visible(field) {
                continue;
            }
            let r = self.ui.field(field);
            let title = match field {
                Field::Gift => tr("VERA:StreamGift"),
                Field::Count if edit.effect == Effect::Credits => tr("VERA:StreamCredits"),
                Field::Count => tr("VERA:StreamCount"),
                Field::Unit => edit
                    .unit_match(&state.catalog)
                    .map(|e| format!("{} ({})", e.display_name, e.id))
                    .unwrap_or_else(|| tr("VERA:StreamUnit")),
            };
            let caption = if field == Field::Unit {
                self.ui.below_list(164., 239., 166., 24.)
            } else {
                PanelRect::new(r.x, r.y - 26. * s, r.w, 24. * s)
            };
            self.label(caption, &title, BODY, 12.4, true, false);
            let focused = m.dashboard.field == Some(field);
            let hover = m.dashboard.hovered == Some(Target::Field(field));
            self.frame(
                r,
                if focused || hover {
                    self.theme.accent
                } else {
                    0x61656d
                },
                WELL,
            );
            self.field_text(r, value, hint, focused);
        }
        if edit.effect.is_units() {
            for d in [-1, 1] {
                self.arrow(Button::Unit(d), d);
            }
        }
        self.label(
            self.ui.below_list(0., 300., 199., 24.),
            &tr("VERA:StreamPlayer"),
            BODY,
            12.4,
            true,
            false,
        );
        let player = m.player(edit.player, houses);
        let name = match player {
            Some(house) if edit.player == 0 => house.display_name.clone(),
            Some(_) => Streamer::seat_label(edit.player),
            None => tr("VERA:StreamMissing"),
        };
        self.stepper(Button::Player, &name, player.map(|h| h.color_rgb));
        if edit.effect != Effect::Credits {
            self.label(
                self.ui.below_list(211., 300., 193., 24.),
                &tr("VERA:StreamLocation"),
                BODY,
                12.4,
                true,
                false,
            );
            self.stepper(Button::Location, &m.location(edit.waypoint), None);
        }
        self.replay_note();
        self.button(Button::Test, &tr("VERA:StreamTest"), Tone::Standard);
        self.button(Button::Save, &tr("VERA:StreamSave"), Tone::Primary);
    }

    fn activity(&mut self) {
        self.table(
            60.,
            295.,
            &[
                (9., 122., "VERA:StreamGiftShort"),
                (144., 250., "VERA:StreamResult"),
            ],
        );
        let m = self.model;
        if m.activity.is_empty() {
            self.label(
                self.rect(12., 84., CONTENT - 24., 270. + self.ui.extra_height),
                &tr("VERA:StreamHistoryEmpty"),
                MUTED,
                13.,
                false,
                true,
            );
        }
        let h = (27. + self.ui.extra_height / 10.).min(44.);
        for (i, event) in m.activity.iter().enumerate() {
            let y = 84. + h * i as f32;
            if i > 0 {
                self.fill(self.rect(1., y, CONTENT - 2., 1.), RULE);
            }
            let ink = if event.success { GOOD } else { RED };
            self.rounded(self.square(9., y + (h - 7.) * 0.5, 7.), 3.5, ink);
            self.text(self.rect(23., y, 107., h), &event.gift, INK);
            self.text(self.rect(144., y, 250., h), &event.result, ink);
        }
        self.label(
            self.ui.below_list(0., 369., CONTENT, 23.),
            &tr("VERA:StreamRecent"),
            MUTED,
            12.5,
            false,
            false,
        );
        self.label(
            self.ui.below_list(0., 394., CONTENT, 23.),
            &tr("VERA:StreamLimit"),
            MUTED,
            12.5,
            false,
            false,
        );
    }
}
