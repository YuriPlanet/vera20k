//! Native dashboard drawing. These instances go only to the second window.
use super::*;
use crate::app::cheat_panel::streamer::{
    Button, Field, Layout, MAX_PRESETS, ROWS, Streamer, Target,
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
    let queued = model.queued_units();
    let counts = if queued > 0 {
        format!("{}  +{queued}", tr("VERA:StreamUnits"))
    } else {
        format!(
            "{}   {} / {MAX_PRESETS}",
            tr("VERA:StreamPresets"),
            model.rows.len()
        )
    };
    view.text_at(
        font,
        ui.rect(244., -76., 176., 30.),
        &counts,
        pal.section_text,
        true,
    );

    draw(view, state, &ui, font, &pal);

    let status = if model.message.is_empty() {
        tr("VERA:StreamLimit")
    } else {
        model.message.clone()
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

    for (b, key) in [
        (Button::Presets, "VERA:StreamPresets"),
        (Button::Activity, "VERA:StreamActivity"),
    ] {
        let tab = ui.button(b);
        let active = model.activity_open == (b == Button::Activity);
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

    let (status, light) = if model.paused {
        ("VERA:StreamPaused", RA2_GOLD)
    } else if model.connected {
        ("VERA:StreamConnected", LED_ON)
    } else if model.running() {
        ("VERA:StreamConnecting", RA2_GOLD)
    } else {
        ("VERA:StreamOffline", TEXT_MUTED)
    };
    view.sunken_crt(rect(0., 0., 219., 29.), None, pal);
    view.fill(rect(8., 10., 9., 9.), light);
    view.text_at(
        font,
        rect(23., 0., 77., 29.),
        "TikFinity",
        TEXT_BRIGHT,
        false,
    );
    view.text_at(font, rect(100., 0., 112., 29.), &tr(status), light, true);
    if model.running() {
        btn(
            view,
            Button::Disconnect,
            &tr("VERA:StreamDisconnect"),
            Danger,
        );
    } else {
        btn(view, Button::Connect, &tr("VERA:StreamConnect"), Primary);
    }
    if model.paused {
        btn(view, Button::Resume, &tr("VERA:StreamResume"), Primary);
    } else {
        btn(view, Button::Pause, &tr("VERA:StreamPause"), Normal);
    }
    let hint = match &model.last_gift {
        Some(last) => tr_fill("VERA:StreamLast", &[("gift", last)]),
        None if model.running() => tr("VERA:StreamWaiting"),
        None => tr("VERA:StreamStart"),
    };
    let hint_width = if model.last_gift.is_some() && !model.activity_open {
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

    if model.activity_open {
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
        (108., 120., "VERA:StreamUnits"),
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
        let unit = state
            .catalog
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(&p.unit))
            .map_or(p.unit.as_str(), |e| e.display_name.as_str());
        let mut units = format!("{}x {unit}", p.count);
        if font.text_width(&units) > 120 {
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
            &model.location(p.waypoint),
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
    let unit = edit
        .unit_match(&state.catalog)
        .map(|entry| format!("{}  ({})", entry.display_name, entry.id))
        .unwrap_or_else(|| tr("VERA:StreamUnit"));
    view.text_at(
        font,
        rect(2., 209., 155., 20.),
        &tr("VERA:StreamGift"),
        pal.section_text,
        false,
    );
    view.text_at(
        font,
        rect(165., 209., 186., 20.),
        &unit,
        pal.section_text,
        false,
    );
    view.text_at(
        font,
        rect(360., 209., 60., 20.),
        &tr("VERA:StreamCount"),
        pal.section_text,
        true,
    );
    for (field, value, placeholder) in [
        (Field::Gift, &edit.gift, "Rose"),
        (Field::Unit, &edit.unit, "E1"),
        (Field::Count, &edit.count, "1-50"),
    ] {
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
    view.text_at(
        font,
        rect(232., 260., 188., 22.),
        &tr("VERA:StreamLocation"),
        pal.section_text,
        false,
    );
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
    view.sunken_crt(rect(258., 284., 134., 28.), None, pal);
    view.text_at(
        font,
        rect(262., 284., 126., 28.),
        &model.location(edit.waypoint),
        TEXT_BRIGHT,
        true,
    );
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
