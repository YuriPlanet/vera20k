//! Viewer Gifts instructions and delivery notices.
use super::*;

pub(super) fn draw(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let s = view.scale;
    let vp = state.snapshot.viewport;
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
