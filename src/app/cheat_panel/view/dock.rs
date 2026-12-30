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
    // Only actual, successful live reinforcements belong in the game capture.
    if !state.open
        && let Some(notice) = &state.streamer.announcement
    {
        let w = (360. * s).min(vp.w);
        let x = vp.x + (vp.w - w) * 0.5;
        let toast = PanelRect::new(x, vp.bottom() - 44. * s, w, 32. * s);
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
}
