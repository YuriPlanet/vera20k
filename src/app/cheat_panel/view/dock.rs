//! Faction-coloured command tiles and the brief result shown after a drop.
use super::*;
use crate::app::cheat_panel::dock::Dock;

// Pixel silhouettes drawn at the command bar's scale, including fractional zoom.
const TOOLS: &[&str] = &[
    "         ####   ",
    "        ####    ",
    "       ####     ",
    "       ####  #  ",
    "       #######  ",
    "      ########  ",
    "     ####  ##   ",
    "    ####        ",
    "   ####         ",
    "  ####          ",
    " #####          ",
    " ## ##          ",
    "  ###           ",
];
fn icon(view: &mut CheatPanelView, tile: PanelRect, art: &[&str], color: Rgba, pressed: bool) {
    let size = (tile.h / 18.).min(tile.w / 19.);
    let shift = if pressed { size } else { 0. };
    let x = tile.x + (tile.w - size * art[0].len() as f32) * 0.5 + shift;
    let y = tile.y + (tile.h - size * art.len() as f32) * 0.5 + shift;
    for (row, data) in art.iter().enumerate() {
        let mut start = None;
        for (i, pixel) in data.bytes().chain([b' ']).enumerate() {
            if pixel == b'#' {
                start.get_or_insert(i);
            } else if let Some(left) = start.take() {
                let x0 = (x + left as f32 * size).round();
                let y0 = (y + row as f32 * size).round();
                let w = (x + i as f32 * size).round() - x0;
                let h = (y + (row + 1) as f32 * size).round() - y0;
                view.fill(PanelRect::new(x0, y0, w.max(1.), h.max(1.)), color);
            }
        }
    }
}

pub(super) fn draw(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    dock: Dock,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let s = view.scale;
    let rect = dock.tools;
    if state.cheats && rect.w > 0. {
        let target = HitTarget::Tools;
        let hovered = state.hovered == Some(target);
        let pressed = state.pressed == Some(target);
        let selected = state.open;
        let color = if hovered || selected {
            RA2_YELLOW
        } else {
            pal.section_text
        };
        let bg = if pressed {
            pal.btn_pressed
        } else if hovered {
            pal.btn_hover
        } else if selected {
            pal.tab_active
        } else {
            pal.tab_bg
        };
        let tile = rect.inset(1., 2.);
        view.bevel_plate(
            tile,
            bg,
            Some(pal.btn_sheen),
            pal.bevel_hi,
            pal.bevel_lo,
            pressed,
        );
        icon(view, tile, TOOLS, color, pressed);
        if state.active_toggle_count() != 0 {
            let d = (tile.h * 0.16).round().max(3.);
            view.fill(
                PanelRect::new(tile.right() - d - 3., tile.y + 3., d, d),
                LED_ON,
            );
        }
    }
    let vp = state.snapshot.viewport;
    if state.cheats && state.hovered == Some(HitTarget::Tools) {
        let tile = dock.tools;
        let text = tr("VERA:CheatPanel");
        let w = ((font.text_width(&text) as f32 + 16.) * s).min(vp.w);
        let x = (tile.x + (tile.w - w) * 0.5).clamp(vp.x, (vp.right() - w).max(vp.x));
        let tip = PanelRect::new(x, tile.y - 26. * s, w, 24. * s);
        if !state.open || !state.layout().panel.contains(tip.x, tip.y) {
            view.fill(tip, CRT_BG);
            view.outline(tip, pal.accent_trim, s);
            view.text_at(font, tip.inset(4. * s, 0.), &text, RA2_YELLOW, true);
        }
    }
    // The audience sees the selected rule and successful deliveries only.
    let stream = &state.streamer;
    // Leave the first game notification line (e.g. the storm warning) clear.
    let mut top = vp.y + 22. * s;
    if !state.open
        && stream.guide_visible()
        && stream.mode == crate::app::cheat_panel::streamer::Mode::Audience
    {
        let w = (386. * s).min(vp.w);
        let left = vp.x + (vp.w - w) * 0.5;
        let row = PanelRect::new(left, top, w, 25. * s);
        view.fill(row, CRT_BG);
        view.outline(row, pal.accent_trim, s);
        let score = stream.audience.wins;
        let label = format!(
            "{}    {}  -  {}    {}",
            crate::i18n::tr_fill("VERA:StreamTeam", &[("n", &1)]),
            score[0],
            score[1],
            crate::i18n::tr_fill("VERA:StreamTeam", &[("n", &2)])
        );
        for seat in [0, 1] {
            if let Some(player) = stream.player(seat, &state.snapshot.houses) {
                let [r, g, b] = player.color_rgb;
                let x = if seat == 0 {
                    left + 8. * s
                } else {
                    row.right() - 18. * s
                };
                view.fill(
                    PanelRect::new(x, top + 7. * s, 10. * s, 10. * s),
                    Rgba(r, g, b, 255),
                );
            }
        }
        view.text_at(font, row.inset(22. * s, 0.), &label, TEXT_BRIGHT, true);
        top += 24. * s;
    }
    if state.open {
        return;
    }
    let h = if stream.announcements.len() + usize::from(stream.guide_visible()) > 1 {
        24.
    } else {
        32.
    };
    for notice in &stream.announcements {
        let w = (386. * s).min(vp.w);
        let x = vp.x + (vp.w - w) * 0.5;
        let toast = PanelRect::new(x, top, w, h * s);
        top += (h - 1.) * s;
        let accent = LED_ON;
        view.fill(toast, CRT_BG);
        view.outline(toast, pal.accent_trim, s);
        view.fill(
            PanelRect::new(x, toast.y, 4. * s, toast.h),
            notice
                .color
                .map_or(pal.accent_trim, |[r, g, b]| Rgba(r, g, b, 255)),
        );
        view.text_at(
            font,
            PanelRect::new(x + 10. * s, toast.y, w * 0.35 - 12. * s, toast.h),
            &notice.gift,
            TEXT_BRIGHT,
            false,
        );
        view.text_at(
            font,
            PanelRect::new(x + w * 0.35, toast.y, w * 0.65 - 8. * s, toast.h),
            &notice.result,
            accent,
            true,
        );
    }
    // A stream of frequent gifts must not starve the joining instructions.
    if stream.guide_visible()
        && let Some(line) = stream.guide.current()
    {
        let w = (386. * s).min(vp.w);
        let x = vp.x + (vp.w - w) * 0.5;
        let box_rect = PanelRect::new(x, top, w, h * s);
        view.fill(box_rect, CRT_BG);
        view.outline(box_rect, pal.accent_trim, s);
        let color = line.color.map_or(RA2_GOLD, |[r, g, b]| Rgba(r, g, b, 255));
        view.fill(PanelRect::new(x, box_rect.y, 4. * s, box_rect.h), color);
        view.text_at(
            font,
            box_rect.inset(8. * s, 0.),
            &line.text(),
            if stream.announcements.is_empty() {
                RA2_GOLD
            } else {
                pal.section_text
            },
            true,
        );
    }
}
