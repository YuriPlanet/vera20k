//! Native dashboard drawing. These instances go only to the second window.
use super::*;
use crate::app::cheat_panel::streamer::{
    Button, Effect, Field, Guide, Layout, Mode, Page, ROWS, Streamer, Target,
};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::app::renderer_state::RendererState;

pub fn dashboard_draws<'a>(
    view: &mut CheatPanelView,
    panel: &CheatPanelState,
    renderer: &'a RendererState,
    size: (u32, u32),
) -> [TexturedDraw<'a>; 2] {
    let state = &panel.data;
    let font = &renderer.bit_font;
    let model = &state.streamer;
    let ui = Layout::new(size);
    let s = ui.scale;
    let pal = palette_for(state.snapshot.theme);
    view.begin(s);
    view.fill(PanelRect::new(0., 0., size.0 as f32, size.1 as f32), CRT_BG);
    view.fill(ui.rect(-12., -78., 444., 528.), pal.body_bg);
    view.fill(ui.rect(-12., -78., 444., 35.), pal.header_bg);
    view.fill(ui.rect(-12., -45., 444., 2.), pal.accent_trim);
    view.fill(ui.rect(0., -69., 3., 16.), RA2_GOLD);
    view.text_at(
        font,
        ui.rect(10., -76., 209., 30.),
        &tr("VERA:ViewerGifts"),
        RA2_YELLOW,
        false,
    );
    let counts = if model.live && !model.starting {
        tr(if model.paused || model.game_paused {
            "VERA:StreamPaused"
        } else {
            "VERA:StreamActive"
        })
    } else {
        tr("VERA:StreamStandby")
    };
    view.text_at(
        font,
        ui.rect(244., -76., 176., 30.),
        &counts,
        if model.active() {
            LED_ON
        } else {
            pal.section_text
        },
        true,
    );

    draw(view, state, &ui, font, &pal);

    let status = if !model.message.is_empty() {
        model.message.clone()
    } else if let Some(why) = model.blocked_reason() {
        why
    } else if model.page == Page::Play && model.guide.preview {
        format!(
            "{}   {}/{}",
            tr("VERA:StreamPreview"),
            model.guide.index + 1,
            model.guide.lines.len()
        )
    } else if model.page == Page::Play && !model.live {
        tr("VERA:StreamReadyHint")
    } else {
        tr("VERA:StreamLimit")
    };
    view.sunken_crt(ui.rect(0., 381., 420., 24.), None, &pal);
    view.text_at(font, ui.rect(6., 381., 408., 24.), &status, RA2_GOLD, false);
    view.text_at(
        font,
        ui.rect(0., 407., 420., 21.),
        &tr("VERA:StreamCapture"),
        pal.section_text,
        true,
    );
    let pause = if model.paused {
        "VERA:StreamResume"
    } else {
        "VERA:StreamPause"
    };
    let shortcuts = format!(
        "Ctrl+Alt+V   {}      Ctrl+Alt+P   {}",
        tr("VERA:ViewerGifts"),
        tr(pause)
    );
    view.text_at(
        font,
        ui.rect(0., 428., 420., 18.),
        &shortcuts,
        TEXT_MUTED,
        true,
    );
    let paint = view.finish_paint(font);
    let mut draws = [
        TexturedDraw {
            texture: renderer.status_screen_fill(),
            instances: Vec::new(),
        },
        TexturedDraw {
            texture: font.atlas(),
            instances: Vec::new(),
        },
    ];
    for (material, range) in paint.runs() {
        let i = match material {
            Material::Solid => SOLIDS,
            Material::Glyphs => TEXTS,
            _ => continue,
        };
        draws[i]
            .instances
            .extend_from_slice(&paint.instances()[range.start as usize..range.end as usize]);
    }
    draws
}

fn draw(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    ui: &Layout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    use ButtonTone::{Danger, Normal, Primary};
    let model = &state.streamer;
    let input = &model.dashboard;
    let s = ui.scale;
    let rect = |x, y, w, h| ui.rect(x, y, w, h);
    let hit = Target::Button;
    let btn = |v: &mut CheatPanelView, b, label: &str, tone| {
        if model.visible(b) {
            button_face(
                v,
                font,
                ui.button(b),
                label,
                input.hovered == Some(hit(b)),
                input.pressed == Some(hit(b)),
                pal,
                tone,
            );
        }
    };

    for (page, key) in [
        (Page::Play, "VERA:StreamPlay"),
        (Page::Editor, "VERA:StreamCustomize"),
        (Page::Activity, "VERA:StreamActivity"),
    ] {
        let b = Button::Tab(page);
        let tab = ui.button(b);
        let active = model.page == page;
        let hover = input.hovered == Some(hit(b));
        let color = if active { RA2_YELLOW } else { TEXT_BRIGHT };
        let fill = if active {
            pal.tab_active
        } else if hover {
            pal.btn_hover
        } else {
            pal.tab_bg
        };
        view.bevel_plate(
            tab,
            fill,
            Some(pal.btn_sheen),
            pal.bevel_hi,
            pal.bevel_lo,
            input.pressed == Some(hit(b)),
        );
        if active {
            view.fill(
                PanelRect::new(tab.x + s, tab.y + s, tab.w - 2. * s, 2. * s),
                RA2_YELLOW,
            );
        }
        view.text_at(font, tab, &tr(key), color, true);
    }

    if model.page == Page::Editor {
        btn(view, Button::Effect(-1), "<", Normal);
        btn(view, Button::Effect(1), ">", Normal);
        view.sunken_crt(rect(33., 0., 354., 29.), None, pal);
        let effect = format!(
            "{}   /   {}",
            tr("VERA:StreamResult"),
            model.edit.effect.label()
        );
        view.text_at(font, rect(39., 0., 342., 29.), &effect, RA2_YELLOW, true);
    } else {
        let (status, light) = if model.connected {
            ("VERA:StreamConnected", LED_ON)
        } else if model.offline {
            ("VERA:StreamOffline", TEXT_MUTED)
        } else {
            ("VERA:StreamLooking", RA2_GOLD)
        };
        let w = if model.live { 219. } else { 301. };
        view.sunken_crt(rect(0., 0., w, 29.), None, pal);
        view.fill(rect(9., 10., 8., 8.), light);
        view.text_at(
            font,
            rect(24., 0., 77., 29.),
            "TikFinity",
            TEXT_BRIGHT,
            false,
        );
        view.text_at(
            font,
            rect(100., 0., w - 108., 29.),
            &tr(status),
            light,
            true,
        );
        btn(
            view,
            Button::Connect,
            &tr(if model.offline {
                "VERA:StreamConnect"
            } else {
                "VERA:StreamRetry"
            }),
            Normal,
        );
        btn(
            view,
            Button::Disconnect,
            &tr("VERA:StreamDisconnect"),
            Normal,
        );
        btn(view, Button::Pause, &tr("VERA:StreamPause"), Normal);
        btn(view, Button::Resume, &tr("VERA:StreamResume"), Primary);
        btn(view, Button::Stop, &tr("VERA:StreamStop"), Danger);
    }
    let hint = if model.page == Page::Editor && model.last_gift.is_none() {
        tr("VERA:StreamEditHint")
    } else if !model.connected {
        tr(if model.offline {
            "VERA:StreamOfflineHint"
        } else {
            "VERA:StreamAutoHint"
        })
    } else if model.live && model.queued() > 0 {
        tr_fill("VERA:StreamQueue", &[("n", &model.queued())])
    } else if let Some(last) = &model.last_gift {
        tr_fill("VERA:StreamLast", &[("gift", last)])
    } else if model.live {
        tr("VERA:StreamWaiting")
    } else {
        tr("VERA:StreamCheckLive")
    };
    let hint_width = if model.visible(Button::UseLast) {
        323.
    } else {
        415.
    };
    if model.dropped > 0 {
        let dropped = tr_fill("VERA:StreamDropped", &[("n", &model.dropped)]);
        view.text_at(
            font,
            rect(3., 32., hint_width - 114., 22.),
            &hint,
            TEXT_MUTED,
            false,
        );
        view.text_at(
            font,
            rect(hint_width - 111., 32., 111., 22.),
            &dropped,
            RA2_GOLD,
            true,
        );
    } else {
        view.text_at(
            font,
            rect(3., 32., hint_width, 22.),
            &hint,
            TEXT_MUTED,
            false,
        );
    }
    btn(view, Button::UseLast, &tr("VERA:StreamUseLast"), Normal);

    if model.page == Page::Play {
        play(view, state, ui, font, pal);
        return;
    }
    if model.page == Page::Activity {
        view.fill(rect(0., 57., 420., 22.), pal.header_bg);
        view.text_at(
            font,
            rect(9., 57., 163., 22.),
            &tr("VERA:StreamGiftShort"),
            pal.section_text,
            false,
        );
        view.text_at(
            font,
            rect(178., 57., 235., 22.),
            &tr("VERA:StreamResult"),
            pal.section_text,
            false,
        );
        view.sunken_crt(rect(0., 79., 420., 268.), None, pal);
        if model.activity.is_empty() {
            view.text_at(
                font,
                rect(7., 90., 406., 230.),
                &tr("VERA:StreamHistoryEmpty"),
                TEXT_MUTED,
                true,
            );
        }
        for (i, notice) in model.activity.iter().enumerate() {
            let y = 83. + i as f32 * 26.;
            if i % 2 == 0 {
                view.fill(rect(3., y, 414., 26.), pal.tab_bg);
            }
            let status = if notice.success { LED_ON } else { RA2_GOLD };
            view.fill(rect(9., y + 10., 6., 6.), status);
            view.text_at(
                font,
                rect(21., y, 152., 26.),
                &notice.gift,
                TEXT_BRIGHT,
                false,
            );
            view.text_at(
                font,
                rect(178., y, 235., 26.),
                &notice.result,
                status,
                false,
            );
        }
        view.text_at(
            font,
            rect(2., 350., 416., 25.),
            &tr("VERA:StreamRecent"),
            TEXT_MUTED,
            true,
        );
        return;
    }

    view.fill(rect(0., 57., 420., 20.), pal.header_bg);
    for (x, w, key) in [
        (9., 95., "VERA:StreamGiftShort"),
        (108., 120., "VERA:StreamResult"),
        (231., 64., "VERA:StreamPlayer"),
        (300., 110., "VERA:StreamLocation"),
    ] {
        view.text_at(
            font,
            rect(x, 57., w, 20.),
            &tr(key),
            pal.section_text,
            false,
        );
    }
    view.sunken_crt(rect(0., 77., 420., 97.), None, pal);
    let houses = &state.snapshot.houses;
    for slot in 0..ROWS {
        let index = model.first + slot;
        let Some(p) = model.rows.get(index) else {
            break;
        };
        let row = ui.row(slot);
        let selected = model.selected == Some(index);
        let color = if selected { RA2_YELLOW } else { TEXT_BRIGHT };
        if selected {
            view.fill(row, pal.row_selected);
            view.fill(PanelRect::new(row.x, row.y, 3. * s, row.h), color);
        } else if input.hovered == Some(hit(Button::Row(index))) {
            view.fill(row, pal.row_hover);
        }
        let y = 79. + slot as f32 * 23.;
        view.text_at(font, rect(9., y, 95., 23.), &p.gift, color, false);
        let mut units = p.result_label(&state.catalog);
        if p.effect.is_units() && font.text_width(&units) > 120 {
            units = format!("{}x {}", p.count, p.unit);
        }
        view.text_at(font, rect(108., y, 120., 23.), &units, color, false);
        let player = model.player(p.player, houses);
        let label = if player.is_none() {
            tr("VERA:StreamMissing")
        } else {
            Streamer::seat_label(p.player)
        };
        if let Some(house) = player {
            let [r, g, b] = house.color_rgb;
            view.fill(rect(231., y + 7., 9., 9.), Rgba(r, g, b, 255));
        }
        view.text_at(font, rect(245., y, 52., 23.), &label, color, false);
        view.text_at(
            font,
            rect(300., y, 91., 23.),
            &if p.effect == Effect::Credits {
                String::new()
            } else {
                model.location(p.waypoint)
            },
            color,
            false,
        );
    }
    if model.rows.is_empty() {
        view.text_at(
            font,
            rect(6., 79., 400., 90.),
            &tr("VERA:StreamEmpty"),
            TEXT_MUTED,
            true,
        );
    }
    btn(view, Button::Scroll(-1), "^", Normal);
    btn(view, Button::Scroll(1), "v", Normal);
    btn(view, Button::New, &tr("VERA:StreamNew"), Normal);
    btn(view, Button::Copy, &tr("VERA:StreamCopy"), Normal);
    btn(view, Button::Paste, &tr("VERA:StreamPaste"), Normal);
    if model.confirm_delete {
        btn(view, Button::Delete, &tr("VERA:StreamDeleteNow"), Danger);
    } else {
        btn(view, Button::Delete, &tr("VERA:StreamDelete"), Normal);
    }

    let edit = &model.edit;
    if edit.effect.is_units() {
        let unit = edit
            .unit_match(&state.catalog)
            .map(|entry| format!("{}  ({})", entry.display_name, entry.id))
            .unwrap_or_else(|| tr("VERA:StreamUnit"));
        view.text_at(
            font,
            rect(165., 209., 186., 20.),
            &unit,
            pal.section_text,
            false,
        );
    } else {
        view.text_at(
            font,
            rect(165., 228., 186., 29.),
            &edit.effect.label(),
            RA2_GOLD,
            true,
        );
    }
    view.text_at(
        font,
        rect(2., 209., 155., 20.),
        &tr("VERA:StreamGift"),
        pal.section_text,
        false,
    );
    if edit.visible(Field::Count) {
        view.text_at(
            font,
            rect(360., 209., 60., 20.),
            &tr("VERA:StreamCount"),
            pal.section_text,
            true,
        );
    }
    for (field, value, placeholder) in [
        (Field::Gift, &edit.gift, "Rose"),
        (Field::Unit, &edit.unit, "E1"),
        (
            Field::Count,
            &edit.count,
            if edit.effect == Effect::Credits {
                "1-5000"
            } else {
                "1-50"
            },
        ),
    ] {
        if !edit.visible(field) {
            continue;
        }
        field_face(
            view,
            font,
            ui.field(field),
            value,
            placeholder,
            input.field == Some(field),
            input.hovered == Some(Target::Field(field)),
            pal,
        );
    }
    for d in [-1, 1] {
        for b in [Button::Unit(d), Button::Player(d), Button::Location(d)] {
            btn(view, b, if d < 0 { "<" } else { ">" }, Normal);
        }
    }
    view.text_at(
        font,
        rect(2., 260., 221., 22.),
        &tr("VERA:StreamPlayer"),
        pal.section_text,
        false,
    );
    if edit.effect != Effect::Credits {
        view.text_at(
            font,
            rect(232., 260., 188., 22.),
            &tr("VERA:StreamLocation"),
            pal.section_text,
            false,
        );
    }
    view.sunken_crt(rect(28., 284., 166., 28.), None, pal);
    if let Some(house) = model.player(edit.player, houses) {
        let [r, g, b] = house.color_rgb;
        view.fill(rect(35., 293., 10., 10.), Rgba(r, g, b, 255));
        view.text_at(
            font,
            rect(51., 284., 137., 28.),
            &if edit.player == 0 {
                house.display_name.clone()
            } else {
                Streamer::seat_label(edit.player)
            },
            TEXT_BRIGHT,
            true,
        );
    } else {
        view.text_at(
            font,
            rect(31., 284., 160., 28.),
            &tr("VERA:StreamMissing"),
            RA2_GOLD,
            true,
        );
    }
    if edit.effect != Effect::Credits {
        view.sunken_crt(rect(258., 284., 134., 28.), None, pal);
        view.text_at(
            font,
            rect(262., 284., 126., 28.),
            &model.location(edit.waypoint),
            TEXT_BRIGHT,
            true,
        );
    }
    view.text_at(
        font,
        rect(0., 315., 420., 24.),
        &tr("VERA:StreamReplay"),
        RA2_GOLD,
        true,
    );
    btn(view, Button::Test, &tr("VERA:StreamTest"), Normal);
    btn(view, Button::Save, &tr("VERA:StreamSave"), Primary);
}

fn play(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    ui: &Layout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let model = &state.streamer;
    let input = &model.dashboard;
    let s = ui.scale;
    let hovered = |b| input.hovered == Some(Target::Button(b));
    let pressed = |b| input.pressed == Some(Target::Button(b));
    let button = |view: &mut CheatPanelView, b, label: &str, tone| {
        button_face(
            view,
            font,
            ui.button(b),
            label,
            hovered(b),
            pressed(b),
            pal,
            tone,
        )
    };
    for mode in Mode::ALL {
        let b = Button::Mode(mode);
        let tile = ui.button(b);
        let at = |x: f32, y: f32, w: f32, h: f32| {
            PanelRect::new(tile.x + x * s, tile.y + y * s, w * s, h * s)
        };
        let selected = model.mode == mode;
        let color = if selected { RA2_YELLOW } else { TEXT_BRIGHT };
        let background = if selected {
            pal.row_selected
        } else if hovered(b) && !model.live {
            pal.btn_hover
        } else {
            pal.tab_bg
        };
        view.fill(tile, background);
        view.outline(
            tile,
            if selected {
                RA2_GOLD
            } else if hovered(b) {
                pal.bevel_hi
            } else {
                pal.bevel_lo
            },
            s,
        );
        if selected {
            view.fill(at(1., 1., 3., 51.), RA2_GOLD);
        }
        let icon: &[&str] = match mode {
            Mode::Reinforcements => &[
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "###########",
                "###########",
                "###########",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
            ],
            Mode::Audience => &[
                "##       ##",
                "###     ###",
                " ###   ### ",
                "  ### ###  ",
                "   #####   ",
                "    ###    ",
                " # ##### # ",
                "  ### ###  ",
                " ###   ### ",
                "# #     # #",
                " #       # ",
            ],
            Mode::Chaos => &[
                "     ##### ",
                "    #####  ",
                "   #####   ",
                "  #####    ",
                " ######### ",
                "  #######  ",
                "    ####   ",
                "   ####    ",
                "   ###     ",
                "  ##       ",
                " #         ",
            ],
            Mode::Custom => &[
                "  ###      ",
                "###########",
                "  ###      ",
                "           ",
                "      ###  ",
                "###########",
                "      ###  ",
                "           ",
                "   ###     ",
                "###########",
                "   ###     ",
            ],
        };
        let ink = if selected { RA2_GOLD } else { pal.section_text };
        for (row, line) in icon.iter().enumerate() {
            for (col, c) in line.bytes().enumerate() {
                if c == b'#' {
                    view.fill(
                        at(12. + col as f32 * 2., 16. + row as f32 * 2., 2., 2.),
                        ink,
                    );
                }
            }
        }
        view.text_at(font, at(43., 5., 158., 22.), &mode.title(), color, false);
        view.text_at(
            font,
            at(43., 26., 158., 21.),
            &mode.description(),
            if selected { TEXT_BRIGHT } else { TEXT_MUTED },
            false,
        );
    }

    let toggle = ui.button(Button::Guide);
    let check = ui.rect(2., 185., 15., 15.);
    view.sunken_crt(check, hovered(Button::Guide).then_some(RA2_GOLD), pal);
    if !model.guide.hidden {
        view.fill(check.inset(3. * s, 3. * s), LED_ON);
    }
    view.text_at(
        font,
        ui.rect(24., 180., toggle.w / s - 25., 25.),
        &tr("VERA:StreamGuide"),
        if hovered(Button::Guide) {
            RA2_YELLOW
        } else {
            pal.section_text
        },
        false,
    );
    if model.visible(Button::GuidePage(1)) {
        for d in [-1, 1] {
            button(
                view,
                Button::GuidePage(d),
                if d < 0 { "<" } else { ">" },
                ButtonTone::Normal,
            );
        }
    }
    if model.visible(Button::CopyGuide) {
        button(
            view,
            Button::CopyGuide,
            &tr("VERA:StreamCopyGuide"),
            ButtonTone::Normal,
        );
    }
    view.sunken_crt(ui.rect(0., 210., 420., 103.), None, pal);
    let lines = &model.guide.lines;
    if lines.is_empty() {
        view.text_at(
            font,
            ui.rect(6., 213., 408., 95.),
            &model
                .blocked_reason()
                .unwrap_or_else(|| tr("VERA:StreamNoRules")),
            RA2_GOLD,
            true,
        );
    }
    let n = lines.len().clamp(1, Guide::ROWS);
    let start = (model.guide.index / n) * n;
    let height = 96. / n as f32;
    for (i, line) in lines.iter().skip(start).take(n).enumerate() {
        let y = 213. + i as f32 * height;
        if i % 2 == 0 {
            view.fill(ui.rect(3., y, 414., height), pal.tab_bg);
        }
        let current = model.guide_visible() && start + i == model.guide.index;
        if current {
            view.fill(ui.rect(3., y, 3., height), RA2_YELLOW);
        }
        if line.recipient.is_empty() {
            view.text_at(
                font,
                ui.rect(10., y, 400., height),
                &line.gift,
                RA2_GOLD,
                true,
            );
        } else {
            view.text_at(
                font,
                ui.rect(11., y, 110., height),
                &line.gift,
                if current { RA2_YELLOW } else { TEXT_BRIGHT },
                false,
            );
            view.text_at(
                font,
                ui.rect(124., y, 163., height),
                &line.result,
                pal.section_text,
                false,
            );
            if let Some([r, g, b]) = line.color {
                view.fill(
                    ui.rect(290., y + (height - 8.) / 2., 8., 8.),
                    Rgba(r, g, b, 255),
                );
            }
            view.text_at(
                font,
                ui.rect(304., y, 107., height),
                &line.recipient,
                TEXT_BRIGHT,
                false,
            );
        }
    }
    view.text_at(
        font,
        ui.rect(0., 315., 420., 24.),
        &tr("VERA:StreamReplay"),
        RA2_GOLD,
        true,
    );
    if model.live {
        let title = if model.starting {
            tr("VERA:StreamStandby")
        } else if model.paused || model.game_paused {
            tr("VERA:StreamPaused")
        } else if model.mode == Mode::Audience {
            model.audience.score()
        } else {
            model.mode.title()
        };
        view.fill(
            ui.rect(0., 342., 420., 32.),
            if model.active() { LED_ON_BG } else { BANNER_BG },
        );
        view.text_at(
            font,
            ui.rect(4., 342., 412., 32.),
            &title,
            if model.active() { LED_ON } else { RA2_GOLD },
            true,
        );
    } else {
        if model.visible(Button::Preview) {
            button(
                view,
                Button::Preview,
                &tr(if model.guide.preview {
                    "VERA:StreamEndPreview"
                } else {
                    "VERA:StreamPreview"
                }),
                ButtonTone::Normal,
            );
        }
        if model.visible(Button::Start) {
            button(
                view,
                Button::Start,
                &tr("VERA:StreamStartLive"),
                ButtonTone::Primary,
            );
        } else {
            view.fill(ui.button(Button::Start), pal.tab_bg);
            view.outline(ui.button(Button::Start), pal.bevel_lo, s);
            view.text_at(
                font,
                ui.button(Button::Start),
                &tr("VERA:StreamStartLive"),
                TEXT_MUTED,
                true,
            );
        }
    }
}
