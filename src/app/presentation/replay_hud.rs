//! Keep replay controls in the same pixel space as the pointer and chat.
//! Houses keep their in-game colours even if the camera moves.

use crate::app::match_diagnostics::{ReplayBar, ReplayButton, ReplayTime};
use crate::app::presentation::text_hud::{TextHud, rgb};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use vera20k_gui::Rect;

const LIGHT: [u8; 3] = [236, 234, 207];
const ACCENT: [u8; 3] = [244, 197, 74];

pub(super) fn draw(
    bar: ReplayBar,
    time: ReplayTime,
    font: &BitFont,
    offset: [f32; 2],
    names: &[(&str, [u8; 3])],
    panels: &mut Vec<SpriteInstance>,
    glyphs: &mut Vec<SpriteInstance>,
) {
    let mut hud = TextHud::named("ReplayControls");
    hud.begin();
    let at = |x: i32, y: i32| [x as f32 + offset[0], y as f32 + offset[1]];
    let mut panel = |x, y, w, h, color, depth| {
        if w > 0 && h > 0 {
            hud.fill(
                Rect::new(x, y, w, h),
                at(x, y),
                [w as f32, h as f32],
                rgb(color),
                depth,
            );
        }
    };
    let x = bar.left;
    let y = bar.top;
    let right = x + bar.width;
    let line = y + bar.height - 11;
    let height = bar.height - 22;
    let handle = bar.x_at(time.shown, time.total);
    panel(x, y, bar.width, bar.height, [12, 19, 23], 0.000219);
    panel(x, y, bar.width, 1, [126, 142, 145], 0.000218);
    // Left grip moves the bar. The right grip resizes it.
    for dx in [6, 10, 14] {
        panel(x + dx, y + 8, 2, height - 8, [142, 164, 170], 0.000217);
    }
    for n in 0..3 {
        panel(
            right - 14 + n * 4,
            y + height - 2 - n * 4,
            2,
            5 + n * 4,
            ACCENT,
            0.000217,
        );
    }
    for (left, width, button) in bar.buttons() {
        panel(
            left,
            y + 4,
            width,
            height,
            if button == ReplayButton::Speed(time.speed) {
                [95, 79, 39]
            } else {
                [47, 61, 66]
            },
            0.000218,
        );
    }
    panel(x + 10, line - 2, bar.width - 20, 4, [84, 95, 99], 0.000218);
    if time.can_seek {
        panel(
            x + 10,
            line - 2,
            bar.x_at(time.position, time.total) - x - 10,
            4,
            ACCENT,
            0.000217,
        );
        let mut stride = time.rate * 60;
        while time.total / stride > (bar.width / 10) as usize {
            stride *= 5;
        }
        for i in (stride..time.total).step_by(stride) {
            panel(
                bar.x_at(i, time.total),
                line - 4,
                1,
                8,
                [183, 187, 174],
                0.000216,
            );
        }
        panel(handle - 3, line - 6, 7, 12, LIGHT, 0.000215);
    }
    let width = |s: &str| font.text_width(s) as i32;
    let row = y + 4 + (height - font.cell_height() as i32) / 2;
    let mut text = |s: &str, left: i32, color| {
        hud.text(
            Rect::new(left, row, width(s), font.cell_height() as i32),
            s,
            at(left, row),
            rgb(color),
            Some((0.000214, 0)),
        );
    };
    for (left, w, button) in bar.buttons() {
        let label = match button {
            ReplayButton::Speed(i) => ReplayTime::speed_label(i).to_owned(),
            ReplayButton::Cycle => ReplayTime::speed_label(time.speed).to_owned(),
            ReplayButton::Back => "-60s".to_owned(),
            ReplayButton::Forward => "+60s".to_owned(),
            _ if time.paused => crate::i18n::tr("VERA:ReplayPlay"),
            _ => crate::i18n::tr("VERA:ReplayPause"),
        };
        let color = match button {
            ReplayButton::Speed(i) if i != time.speed => LIGHT,
            ReplayButton::Speed(_) | ReplayButton::Cycle | ReplayButton::PlayPause => ACCENT,
            _ if time.can_seek => LIGHT,
            _ => [110, 118, 120],
        };
        text(&label, left + (w - width(&label)) / 2, color);
    }
    let clock = if time.failed {
        format!(
            "{}  {}",
            crate::i18n::tr("VERA:ReplaySeekFailed"),
            time.clock(time.position)
        )
    } else if time.seeking {
        format!("{} > {}", time.clock(time.position), time.clock(time.shown))
    } else {
        format!("{} / {}", time.clock(time.shown), time.clock(time.total))
    };
    let start = bar.buttons().last().map_or(x, |(left, w, _)| left + w + 7);
    let clock = if width(&clock) <= right - 20 - start {
        clock
    } else {
        time.clock(time.shown)
    };
    let end = right - 20 - width(&clock);
    if end >= start {
        text(
            &clock,
            end,
            if time.seeking || time.dragging {
                ACCENT
            } else {
                LIGHT
            },
        );
    }
    if let &[(first, a), (second, b)] = names {
        let separator = "  vs  ";
        let middle = width(first) + width(second) + width(separator);
        let room = end - start;
        if middle + 10 <= room {
            let left = start + (room - middle) / 2;
            text(first, left, a);
            text(separator, left + width(first), [154, 168, 170]);
            text(second, left + width(first) + width(separator), b);
        }
    }
    hud.finish(font);
    panels.extend(hud.boxes().copied());
    glyphs.extend(hud.glyphs().copied());
}
