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
const ANTENNA: &[&str] = &[
    "  #         #  ",
    " #  #     #  # ",
    "#  #   #   #  #",
    "#  #  ###  #  #",
    "#  #   #   #  #",
    " #  #  #  #  # ",
    "  #   ###   #  ",
    "      # #      ",
    "     #   #     ",
    "     #####     ",
    "    #     #    ",
    "    #     #    ",
    "   #########   ",
];
const RESUME: &[&str] = &[
    "#        ",
    "###      ",
    "#####    ",
    "#######  ",
    "#########",
    "#######  ",
    "#####    ",
    "###      ",
    "#        ",
];
const PAUSE: &[&str] = &["###   ###"; 10];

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
    let stream = &state.streamer;
    let light = if stream.paused || (stream.running() && !stream.connected) {
        RA2_GOLD
    } else if stream.connected {
        LED_ON
    } else {
        TEXT_MUTED
    };
    let pause = HitTarget::QuickPause(stream.paused);
    let s = view.scale;
    let mut tooltip = None;
    for (target, rect, art, label, active) in [
        (
            HitTarget::Tools,
            dock.tools,
            TOOLS,
            "VERA:CheatPanel",
            state.tab != CheatTab::Streamer,
        ),
        (
            HitTarget::ViewerGifts,
            dock.gifts,
            ANTENNA,
            "VERA:ViewerGifts",
            state.tab == CheatTab::Streamer,
        ),
        (
            pause,
            dock.pause,
            if stream.paused { RESUME } else { PAUSE },
            if stream.paused {
                "VERA:StreamResume"
            } else {
                "VERA:StreamPause"
            },
            false,
        ),
    ] {
        if rect.w == 0. || (target == pause && !stream.connected) {
            continue;
        }
        let hovered = state.hovered == Some(target);
        let pressed = state.pressed == Some(target);
        let selected = state.open && active;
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
        icon(view, tile, art, color, pressed);
        let indicator = match target {
            HitTarget::ViewerGifts => Some(light),
            HitTarget::Tools if state.active_toggle_count() != 0 => Some(LED_ON),
            _ => None,
        };
        if let Some(led) = indicator {
            let d = (tile.h * 0.16).round().max(3.);
            view.fill(
                PanelRect::new(tile.right() - d - 3., tile.y + 3., d, d),
                led,
            );
        }
        if hovered {
            tooltip = Some((rect, label));
        }
    }
    let vp = state.snapshot.viewport;
    if let Some((tile, key)) = tooltip {
        let text = tr(key);
        let w = ((font.text_width(&text) as f32 + 16.) * s).min(vp.w);
        let x = (tile.x + (tile.w - w) * 0.5).clamp(vp.x, (vp.right() - w).max(vp.x));
        let tip = PanelRect::new(x, tile.y - 26. * s, w, 24. * s);
        if !state.open || !state.layout().panel.contains(tip.x, tip.y) {
            view.fill(tip, CRT_BG);
            view.outline(tip, pal.accent_trim, s);
            view.text_at(font, tip.inset(4. * s, 0.), &text, RA2_YELLOW, true);
        }
    } else if !state.open
        && let Some(alert) = &stream.connection_alert
    {
        let w = (420. * s).min(vp.w);
        let toast = PanelRect::new(vp.x + (vp.w - w) * 0.5, vp.bottom() - 44. * s, w, 32. * s);
        view.fill(toast, CRT_BG);
        view.outline(toast, RA2_GOLD, s);
        view.text_at(font, toast.inset(6. * s, 0.), alert, RA2_GOLD, true);
    } else if !state.open
        && stream.toast_until.is_some()
        && let Some(notice) = stream.activity.front()
    {
        let w = (330. * s).min(vp.w);
        let x = vp.x + (vp.w - w) * 0.5;
        let toast = PanelRect::new(x, vp.bottom() - 44. * s, w, 32. * s);
        let accent = if notice.success { LED_ON } else { RA2_GOLD };
        view.fill(toast, CRT_BG);
        view.outline(toast, pal.accent_trim, s);
        view.fill(PanelRect::new(x, toast.y, 4. * s, toast.h), accent);
        view.text_at(
            font,
            PanelRect::new(x + 10. * s, toast.y, w * 0.43 - 12. * s, toast.h),
            &notice.gift,
            TEXT_BRIGHT,
            false,
        );
        view.text_at(
            font,
            PanelRect::new(x + w * 0.43, toast.y, w * 0.57 - 8. * s, toast.h),
            &notice.result,
            accent,
            true,
        );
    }
}
