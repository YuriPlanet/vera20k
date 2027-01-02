//! The streamer's desktop window has a separate theme and font. Only the
//! viewer instructions and successful deliveries use the in-game HUD.
mod menus;
mod paint;
mod picker;

use super::{BitFont, CheatPanelData, CheatPanelState, CheatPanelTheme, PanelRect, tr, tr_fill};
use crate::app::cheat_panel::streamer::{
    Button, CONTENT, Effect, Field, Guide, Layout, Menu, Mode, Page, Source, Streamer, Target,
};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::render::batch::BatchTexture;
use crate::render::bit_font::TextWeight;
use paint::*;

pub fn dashboard_draws<'a>(
    font: &'a BitFont,
    panel: &CheatPanelState,
    fill: &'a BatchTexture,
    size: (u32, u32),
) -> Vec<TexturedDraw<'a>> {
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
    match state.streamer.page {
        Page::Play if state.streamer.live => canvas.compact(state),
        Page::Play => canvas.setup(),
        Page::Editor if state.streamer.live => canvas.setup(),
        Page::Editor if state.streamer.dashboard.picker.is_some() => canvas.gift_picker(),
        Page::Editor => canvas.editor(state),
        Page::Activity => canvas.activity(),
    }
    let layers = |canvas: &mut Canvas<'_>| {
        [
            TexturedDraw {
                texture: fill,
                instances: std::mem::take(&mut canvas.shapes),
            },
            TexturedDraw {
                texture: font.atlas(),
                instances: std::mem::take(&mut canvas.glyphs),
            },
        ]
    };
    let mut draws = Vec::from(layers(&mut canvas));
    // A pop-up needs a second pair of layers so underlying text cannot bleed through.
    if let Some(menu) = state.streamer.dashboard.menu {
        canvas.popup(menu);
        draws.extend(layers(&mut canvas));
    }
    draws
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
        let page = self.rect(
            -11.,
            -12.,
            CONTENT + 22.,
            self.ui.profile.size().1 as f32 - 45. + self.ui.extra_height,
        );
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
        if model.live {
            let (key, color) = if model.starting {
                ("VERA:StreamStandby", DIM)
            } else if model.active() {
                ("VERA:StreamActive", GOOD)
            } else {
                ("VERA:StreamPaused", GOLD)
            };
            self.rounded(self.square(279., -29., 8.), 4., color);
            self.label(
                self.rect(294., -39., 87., 28.),
                &tr(key),
                color,
                12.8,
                true,
                false,
            );
        }
        let help = Button::Menu(Menu::Help);
        let r = self.ui.button(help);
        if self.hovered(help) || model.dashboard.menu == Some(Menu::Help) {
            self.rounded(r, 3., CONTROL);
        }
        self.label(r, "?", BODY, 15., true, true);
    }

    fn link(&mut self) {
        let m = self.model;
        let (state, color) = if m.connected {
            ("VERA:StreamConnected", GOOD)
        } else if m.offline {
            ("VERA:StreamOffline", MUTED)
        } else {
            ("VERA:StreamLooking", GOLD)
        };
        self.label(
            self.rect(0., 0., 72., 27.),
            "TikFinity",
            INK,
            14.,
            true,
            false,
        );
        self.rounded(self.square(75., 10., 8.), 4., color);
        self.text(
            self.rect(90., 0., if m.live { 115. } else { 205. }, 27.),
            &tr(state),
            color,
        );
        if m.live {
            self.transport();
        } else if m.connected {
            self.button(
                Button::Disconnect,
                &tr("VERA:StreamDisconnect"),
                Tone::Standard,
            );
        } else {
            self.button(
                Button::Connect,
                &tr(if m.offline {
                    "VERA:StreamConnect"
                } else {
                    "VERA:StreamRetry"
                }),
                Tone::Standard,
            );
        }
    }

    fn transport(&mut self) {
        if self.model.paused {
            self.button(Button::Resume, &tr("VERA:StreamResume"), Tone::Primary);
        } else {
            self.button(Button::Pause, &tr("VERA:StreamPause"), Tone::Standard);
        }
        self.button(Button::Stop, &tr("VERA:StreamStop"), Tone::Danger);
    }

    fn guide_control(&mut self) {
        self.dropdown(Menu::Guide, &tr("VERA:StreamGuideMenu"));
    }

    fn setup(&mut self) {
        let m = self.model;
        if m.live {
            // The Customize tab shows the active rules until the stream stops.
            self.label(
                self.rect(0., 0., CONTENT, 28.),
                &m.mode.title(),
                INK,
                15.,
                true,
                false,
            );
            self.text(
                self.rect(0., 34., CONTENT, 28.),
                &tr("VERA:StreamStopFirst"),
                MUTED,
            );
        } else {
            self.link();
            self.label(
                self.rect(0., 36., 65., 30.),
                &tr("VERA:StreamMode"),
                BODY,
                12.8,
                true,
                false,
            );
            self.dropdown(Menu::Modes, &m.mode.title());
        }
        self.rules();
        self.guide_control();
        if m.live {
            self.transport();
        } else {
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
        let mut end = CONTENT;
        if m.visible(Button::GuidePage(1)) {
            for d in [-1, 1] {
                self.arrow(Button::GuidePage(d), d);
            }
            let count = m.guide.lines.len().div_ceil(Guide::ROWS);
            self.label(
                self.ui.below_list(287., 226., 54., 23.),
                &format!("{} / {count}", m.guide_page() + 1),
                BODY,
                12.4,
                false,
                true,
            );
            end = 284.;
        }
        if let Some(key) = m.dashboard_notice() {
            self.notice(key, 226., end);
            return;
        }
        let (hint, color) = if m.live {
            (String::new(), MUTED)
        } else if !m.message.is_empty() {
            (m.message.clone(), self.theme.highlight)
        } else if m.guide.preview {
            (
                format!(
                    "{}    {} / {}",
                    tr("VERA:StreamPreview"),
                    m.guide.index + 1,
                    m.guide.lines.len()
                ),
                self.theme.accent,
            )
        } else if !m.connected {
            (
                tr(if m.offline {
                    "VERA:StreamOfflineHint"
                } else {
                    "VERA:StreamAutoHint"
                }),
                MUTED,
            )
        } else if m.guide.lines.is_empty() {
            (String::new(), MUTED)
        } else {
            (tr("VERA:StreamCheckLive"), MUTED)
        };
        let end = self.skipped(226., end);
        self.label(
            self.ui.below_list(0., 226., end, 23.),
            &hint,
            color,
            12.5,
            false,
            false,
        );
    }

    fn notice(&mut self, key: &str, y: f32, end: f32) {
        let color = match key {
            "VERA:StreamReplay" | "VERA:StreamGamePaused" | "VERA:StreamResumeToStart" => GOLD,
            "VERA:StreamCopyError" | "VERA:StreamModeSaveFailed" => RED,
            _ => self.theme.highlight,
        };
        self.label(
            self.ui.below_list(0., y, end, 23.),
            &tr(key),
            color,
            12.4,
            false,
            false,
        );
    }

    /// Reserve only the width needed by the localized count on the right.
    fn skipped(&mut self, y: f32, end: f32) -> f32 {
        if self.model.dropped == 0 {
            return end;
        }
        let text = tr_fill("VERA:StreamDropped", &[("n", &self.model.dropped)]);
        let width = (self.font.text_width_weighted(&text, TextWeight::Bold) as f32 + 2.).min(end);
        self.label(
            self.ui.below_list(end - width, y, width, 23.),
            &text,
            RED,
            12.3,
            true,
            true,
        );
        (end - width - 8.).max(0.)
    }

    fn compact(&mut self, state: &CheatPanelData) {
        let m = self.model;
        let audience = m.mode == Mode::Audience;
        let heading = if audience {
            format!(
                "{}    ·    {}",
                m.mode.title(),
                tr_fill("VERA:StreamRound", &[("round", &m.audience.round())])
            )
        } else if let Some(progress) = m.like_progress() {
            format!("{}    ·    {progress}", m.mode.title())
        } else {
            m.mode.title()
        };
        self.label(
            self.rect(0., 0., CONTENT, 24.),
            &heading,
            if audience { MUTED } else { INK },
            if audience { 12.6 } else { 15. },
            !audience,
            true,
        );
        if audience {
            let wins = m.audience.wins;
            self.label(
                self.rect(135., 22., 134., 31.),
                &format!("{}  –  {}", wins[0], wins[1]),
                INK,
                21.,
                true,
                true,
            );
            for (seat, x) in [(0, 4.), (1, 276.)] {
                if let Some(house) = m.player(seat, &state.snapshot.houses) {
                    self.rounded(
                        self.square(x + 9., 33., 10.),
                        2.,
                        player_color(house.color_rgb),
                    );
                }
                self.label(
                    self.rect(x + 24., 22., 94., 31.),
                    &tr_fill("VERA:StreamTeam", &[("n", &(seat + 1))]),
                    BODY,
                    14.,
                    true,
                    true,
                );
            }
        }
        let top = if audience { 57. } else { 32. };
        let height = 140. - top + self.ui.extra_height;
        self.frame(self.rect(0., top, CONTENT, height), BORDER, WELL);
        if m.recent == 0 {
            let key = if m.starting {
                "VERA:StreamStandby"
            } else if !m.active() {
                "VERA:StreamPaused"
            } else {
                "VERA:StreamWaiting"
            };
            self.label(
                self.rect(10., top, CONTENT - 20., height),
                &tr(key),
                MUTED,
                12.8,
                false,
                true,
            );
        }
        let h = ((height - 2.) / 3.).min(50.);
        for (i, event) in m.activity.iter().take(m.recent).enumerate() {
            let y = top + 1. + i as f32 * h;
            if i > 0 {
                self.fill(self.rect(1., y, CONTENT - 2., 1.), RULE);
            }
            self.text(self.rect(10., y, 107., h), &event.gift, INK);
            let right = if let Some(target) = &event.recipient {
                self.label(self.rect(300., y, 94., h), target, MUTED, 12.5, false, true);
                296.
            } else {
                393.
            };
            self.text(
                self.rect(125., y, right - 125., h),
                &event.result,
                if event.success { GOOD } else { RED },
            );
        }
        self.guide_control();
        self.transport();
        if let Some(key) = m.dashboard_notice() {
            self.notice(key, 141., CONTENT);
            return;
        }
        let count = m.queued();
        let end = self.skipped(141., CONTENT);
        if count > 0 {
            self.label(
                self.ui.below_list(0., 141., end, 23.),
                &tr_fill("VERA:StreamQueue", &[("n", &count)]),
                GOLD,
                12.,
                false,
                false,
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
            76.,
            146.,
            &[
                (9., 95., "VERA:StreamTrigger"),
                (117., 157., "VERA:StreamResult"),
                (289., 108., "VERA:StreamPlayer"),
            ],
        );
        if lines.is_empty() {
            self.text(
                self.rect(10., 100., CONTENT - 20., 121. + self.ui.extra_height),
                &m.blocked_reason()
                    .unwrap_or_else(|| tr("VERA:StreamNoRules")),
                MUTED,
            );
            return;
        }
        let page = Guide::ROWS;
        let start = m.guide_page() * page;
        let count = page.min(lines.len());
        let height = ((121. + self.ui.extra_height) / count as f32).min(44.);
        for (i, line) in lines.iter().skip(start).take(page).enumerate() {
            let y = 100. + i as f32 * height;
            let selected = !m.live && m.guide_visible() && start + i == m.guide.index;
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
        self.label(
            self.rect(0., 0., 107., 27.),
            &tr("VERA:StreamResult"),
            INK,
            14.,
            true,
            false,
        );
        self.stepper(Button::Effect, &edit.effect.label(), None);
        let hint = if !m.message.is_empty() {
            m.message.clone()
        } else if edit.likes {
            tr("VERA:StreamLikeHint")
        } else if let Some(last) = m.recent_gifts.front() {
            tr_fill("VERA:StreamLast", &[("gift", &last.description())])
        } else {
            tr("VERA:StreamEditHint")
        };
        let end = if m.visible(Button::UseLast) {
            self.button(Button::UseLast, &tr("VERA:StreamUseLast"), Tone::Standard);
            295.
        } else {
            CONTENT
        };
        self.label(
            self.rect(0., 29., end, 23.),
            &hint,
            if m.message.is_empty() {
                MUTED
            } else {
                self.theme.highlight
            },
            12.5,
            false,
            false,
        );
        self.table(
            60.,
            133.,
            &[
                (8., 76., "VERA:StreamTrigger"),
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
            self.text(self.rect(8., y, 79., h), &m.trigger_label(p), INK);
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
        self.button(
            Button::Browse(Source::Catalog),
            &tr("VERA:StreamCatalog"),
            Tone::Standard,
        );
        self.button(
            Button::Browse(Source::Recent),
            &format!("{} ({})", tr("VERA:StreamReceived"), m.recent_gifts.len()),
            Tone::Standard,
        );
        self.button(
            Button::Likes,
            &tr("VERA:StreamTaps"),
            if edit.likes {
                Tone::Primary
            } else {
                Tone::Standard
            },
        );
        for (field, value, hint) in [
            (Field::Gift, &edit.gift, "Rose"),
            (Field::Threshold, &edit.threshold, "100"),
            (Field::Cooldown, &edit.cooldown, "5"),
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
                Field::Threshold => tr("VERA:StreamEvery"),
                Field::Cooldown => tr("VERA:StreamDelay"),
                Field::Count if edit.effect == Effect::Credits => tr("VERA:StreamCredits"),
                Field::Count => tr("VERA:StreamCount"),
                Field::Unit => edit
                    .unit_match(&state.catalog)
                    .map(|e| format!("{} ({})", e.display_name, e.id))
                    .unwrap_or_else(|| tr("VERA:StreamUnit")),
            };
            let caption = if field == Field::Unit {
                self.ui.below_list(164., 277., 166., 24.)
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
            self.ui.below_list(0., 338., 199., 24.),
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
                self.ui.below_list(211., 338., 193., 24.),
                &tr("VERA:StreamLocation"),
                BODY,
                12.4,
                true,
                false,
            );
            self.stepper(Button::Location, &m.location(edit.waypoint), None);
        }
        if let Some((key @ "VERA:StreamModeSaveFailed", _)) = m.dashboard.feedback {
            // The preset file can succeed even if saving the mode failed.
            self.notice(key, 402., CONTENT);
        } else if self.hovered(Button::Test)
            || matches!(m.dashboard.feedback, Some(("VERA:StreamReplay", _)))
        {
            self.label(
                self.ui.below_list(0., 402., CONTENT, 25.),
                &tr("VERA:StreamReplay"),
                GOLD,
                12.4,
                false,
                false,
            );
        }
        self.button(Button::Test, &tr("VERA:StreamTest"), Tone::Standard);
        self.button(Button::Save, &tr("VERA:StreamSave"), Tone::Primary);
    }

    fn activity(&mut self) {
        self.link();
        let m = self.model;
        let hint = if m.game_paused && m.connected {
            tr("VERA:StreamGamePaused")
        } else if m.live && m.mode == Mode::Audience {
            m.audience.score()
        } else if !m.message.is_empty() && !m.connected {
            m.message.clone()
        } else {
            m.mode.title()
        };
        self.label(
            self.rect(0., 29., CONTENT, 23.),
            &hint,
            MUTED,
            12.5,
            false,
            false,
        );
        self.table(
            60.,
            295.,
            &[
                (9., 122., "VERA:StreamTrigger"),
                (144., 250., "VERA:StreamResult"),
            ],
        );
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
            let detail = match &event.recipient {
                Some(player) => format!("{player}   {}", event.result),
                None => event.result.clone(),
            };
            self.text(self.rect(144., y, 250., h), &detail, ink);
        }
        let end = self.skipped(369., CONTENT);
        self.label(
            self.ui.below_list(0., 369., end, 23.),
            &tr("VERA:StreamRecent"),
            MUTED,
            12.5,
            false,
            false,
        );
        if m.queued() > 0 {
            self.text(
                self.ui.below_list(0., 394., CONTENT, 23.),
                &tr_fill("VERA:StreamQueue", &[("n", &m.queued())]),
                GOLD,
            );
        }
    }
}
