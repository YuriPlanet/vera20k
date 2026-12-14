//! The experimental in-match chat box (`[VERA] ChatBox=yes`), drawn into
//! the message HUD at the battlefield's bottom-left corner
//! (`Layer::Presentation`). The box's state and layout live in
//! [`crate::ui::chat_box`]; this file only paints them.

use crate::app::presentation::text_hud::{TextHud, rgb};
use crate::render::bit_font::BitFont;
use crate::ui::chat_box::{
    BoxRect, ChatBox, ChatBoxLayout, ChatDestination, ChatLine, ChatLineKind, ChatTab,
};

/// The box's background, a dark red-brown like the game's own panels.
const BACKGROUND: [f32; 3] = [20.0 / 255.0, 4.0 / 255.0, 4.0 / 255.0];
const STAMP_RGB: [f32; 3] = [0.55, 0.55, 0.55];
const HINT_RGB: [f32; 3] = [0.62, 0.62, 0.62];

const DEPTH_BACK: f32 = 0.000_24;
const DEPTH_BAR: f32 = 0.000_235;
const DEPTH_MARK: f32 = 0.000_23;
const DEPTH_SHADOW: f32 = 0.000_221;
const DEPTH_TEXT: f32 = 0.000_22;

/// What the box drew this frame: its layout and the names in its log, for
/// clicks ([`ChatBox::set_drawn`]).
pub(crate) struct ChatBoxDrawn {
    pub layout: ChatBoxLayout,
    pub names: Vec<(BoxRect, String)>,
}

/// One coloured run of a log row; `name` makes it clickable.
struct Run {
    text: String,
    rgb: [f32; 3],
    name: Option<String>,
}

/// Paints the box into `hud`, between its `begin` and `finish`.
/// `typed` is the line being typed, with any IME composition after it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_chat_box(
    font: &BitFont,
    chat_box: &ChatBox,
    tactical: BoxRect,
    typed: Option<(&str, Option<&str>)>,
    now_ms: u64,
    camera: [f32; 2],
    hud: &mut TextHud,
) -> ChatBoxDrawn {
    let line_height = font.cell_height().ceil() as i32 + 2;
    let layout = chat_box.layout(tactical, line_height, now_ms);
    let pen = Pen { font, camera };
    let mut names = Vec::new();

    if layout.full {
        pen.fill(hud, layout.frame, BACKGROUND, 0.6, DEPTH_BACK);
        draw_tabs(&pen, chat_box, &layout, hud);
    } else {
        pen.fill(hud, layout.log, BACKGROUND, 0.3, DEPTH_BACK);
        pen.fill(hud, layout.input, BACKGROUND, 0.6, DEPTH_BACK);
    }

    let rows = log_rows(font, chat_box, &layout);
    let mut y = layout.log.y + layout.log.h - 4 - line_height * rows.len() as i32;
    for row in &rows {
        let mut x = layout.log.x + 4 + row.0;
        for run in &row.1 {
            let width = font.text_width(&run.text) as i32;
            pen.text(hud, x, y, &run.text, run.rgb);
            if let Some(name) = &run.name {
                names.push((BoxRect::new(x, y, width, line_height), name.clone()));
            }
            x += width;
        }
        y += line_height;
    }

    draw_input(&pen, chat_box, &layout, typed, hud);
    ChatBoxDrawn { layout, names }
}

struct Pen<'a> {
    font: &'a BitFont,
    camera: [f32; 2],
}

impl Pen<'_> {
    fn fill(&self, hud: &mut TextHud, rect: BoxRect, color: [f32; 3], alpha: f32, depth: f32) {
        let rgba = vera20k_gui::Rgba(
            (color[0] * 255.0).round() as u8,
            (color[1] * 255.0).round() as u8,
            (color[2] * 255.0).round() as u8,
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        hud.fill_tinted(
            vera20k_gui::Rect::new(rect.x, rect.y, rect.w, rect.h),
            [
                rect.x as f32 + self.camera[0],
                rect.y as f32 + self.camera[1],
            ],
            [rect.w as f32, rect.h as f32],
            rgba,
            depth,
            Some(color),
        );
    }

    /// `text` with a one-pixel shadow, so it reads over any ground.
    fn text(&self, hud: &mut TextHud, x: i32, y: i32, text: &str, color: [f32; 3]) {
        if text.is_empty() {
            return;
        }
        let width = self.font.text_width(text) as i32;
        let height = self.font.cell_height().ceil() as i32;
        for (dx, tint, depth) in [(1, [0.0; 3], DEPTH_SHADOW), (0, color, DEPTH_TEXT)] {
            hud.text_tinted(
                vera20k_gui::Rect::new(x + dx, y + dx, width, height),
                text,
                [
                    (x + dx) as f32 + self.camera[0],
                    (y + dx) as f32 + self.camera[1],
                ],
                rgb(tint.map(|c| (c * 255.0).round() as u8)),
                depth,
                None,
                Some(tint),
            );
        }
    }
}

fn tab_name(tab: ChatTab) -> String {
    crate::i18n::tr(match tab {
        ChatTab::All => "VERA:ChatTabAll",
        ChatTab::Allied => "VERA:ChatTabAllied",
        ChatTab::System => "VERA:ChatTabSystem",
        ChatTab::Pm => "VERA:ChatTabPm",
    })
}

fn draw_tabs(pen: &Pen<'_>, chat_box: &ChatBox, layout: &ChatBoxLayout, hud: &mut TextHud) {
    let Some(tabs) = layout.tabs else {
        return;
    };
    let bar_y = tabs[0].y;
    let bar = BoxRect::new(layout.frame.x, bar_y, layout.frame.w, tabs[0].h);
    pen.fill(hud, bar, [0.0; 3], 0.35, DEPTH_BAR);
    for (tab, rect) in ChatTab::ALL.into_iter().zip(tabs) {
        let active = chat_box.tab() == tab;
        if active {
            pen.fill(hud, rect, BACKGROUND, 0.9, DEPTH_MARK);
            let line = BoxRect::new(rect.x, rect.y + rect.h - 2, rect.w, 2);
            pen.fill(hud, line, tab.accent(), 1.0, DEPTH_MARK);
        }
        let mut label = tab_name(tab);
        let unread = chat_box.unread(tab);
        if unread > 0 && !active {
            label.push_str(&format!(" {}", unread.min(99)));
        }
        let color = if active || unread > 0 {
            tab.accent()
        } else {
            HINT_RGB
        };
        let width = pen.font.text_width(&label) as i32;
        let x = rect.x + ((rect.w - width) / 2).max(2);
        pen.text(hud, x, rect.y + 3, &label, color);
    }
    if let Some(expand) = layout.expand {
        let mark = if chat_box.tall() { "-" } else { "+" };
        let width = pen.font.text_width(mark) as i32;
        pen.text(
            hud,
            expand.x + (expand.w - width) / 2,
            expand.y + 3,
            mark,
            HINT_RGB,
        );
    }
    if let Some(grip) = layout.grip {
        // Three steps of dots towards the top-right corner.
        for step in 0..3 {
            for dot in 0..=step {
                let x = grip.x + grip.w - 4 - (step - dot) * 4;
                let y = grip.y + 2 + dot * 4;
                pen.fill(hud, BoxRect::new(x, y, 2, 2), HINT_RGB, 1.0, DEPTH_MARK);
            }
        }
    }
}

/// The log's rows, oldest first, each its indent and runs: the box's tab's
/// newest lines, wrapped to the box's width, as many rows as the log holds.
fn log_rows(font: &BitFont, chat_box: &ChatBox, layout: &ChatBoxLayout) -> Vec<(i32, Vec<Run>)> {
    let width = layout.log.w - 8;
    let mut rows: Vec<(i32, Vec<Run>)> = Vec::new();
    for line in chat_box.lines(chat_box.tab(), layout.lines).iter().rev() {
        let mut wrapped = wrap_line(font, line, width);
        wrapped.extend(rows.drain(..));
        rows = wrapped;
        if rows.len() >= layout.lines {
            break;
        }
    }
    let extra = rows.len().saturating_sub(layout.lines);
    rows.drain(..extra);
    rows
}

fn line_runs(line: &ChatLine) -> (Vec<Run>, [f32; 3]) {
    let mut runs = vec![Run {
        text: format!("{} ", line.stamp()),
        rgb: STAMP_RGB,
        name: None,
    }];
    let body = match &line.kind {
        ChatLineKind::System => line.rgb,
        kind => kind
            .accent_tab()
            .map_or(ChatTab::All.accent(), ChatTab::accent),
    };
    let tag = match &line.kind {
        ChatLineKind::Allied => Some(crate::i18n::tr("VERA:ChatBoxTagAllied")),
        ChatLineKind::PmFrom => Some(crate::i18n::tr("VERA:ChatBoxTagPm")),
        ChatLineKind::PmTo { .. } => Some(crate::i18n::tr("VERA:ChatBoxTagPmTo")),
        _ => None,
    };
    if let Some(tag) = tag {
        runs.push(Run {
            text: format!("{tag} "),
            rgb: body,
            name: None,
        });
    }
    let (shown, clicks) = match &line.kind {
        ChatLineKind::PmTo { to } => (Some(to.clone()), Some(to.clone())),
        ChatLineKind::System => (line.sender.clone(), None),
        _ => (line.sender.clone(), line.sender.clone()),
    };
    if let Some(name) = shown {
        runs.push(Run {
            text: format!("{name}: "),
            rgb: if clicks.is_some() { line.rgb } else { body },
            name: clicks,
        });
    }
    (runs, body)
}

/// One log line as rows: the stamp, tag and name lead the first; the text
/// fills the rest and wraps under the name, a word at a time where it can.
fn wrap_line(font: &BitFont, line: &ChatLine, width: i32) -> Vec<(i32, Vec<Run>)> {
    let (lead, body) = line_runs(line);
    let indent = font.text_width(&lead[0].text) as i32;
    let lead_width: i32 = lead
        .iter()
        .map(|run| font.text_width(&run.text) as i32)
        .sum();
    let fits = |text: &str, room: i32| font.text_width(text) as i32 <= room;
    // The text's pieces, a row each; the first goes after the lead.
    let mut pieces: Vec<String> = Vec::new();
    let mut room = (width - lead_width).max(1);
    let mut current = String::new();
    for word in line.text.split_inclusive(' ') {
        let candidate = format!("{current}{word}");
        if fits(candidate.trim_end(), room) {
            current = candidate;
            continue;
        }
        if !current.is_empty() || pieces.is_empty() {
            pieces.push(std::mem::take(&mut current));
            room = (width - indent).max(1);
        }
        // A word wider than a row breaks where it must.
        let mut rest = word.to_string();
        while !fits(rest.trim_end(), room) && rest.chars().count() > 1 {
            let mut cut = String::new();
            for ch in rest.chars() {
                let mut next = cut.clone();
                next.push(ch);
                if !fits(&next, room) && !cut.is_empty() {
                    break;
                }
                cut = next;
            }
            rest = rest[cut.len()..].to_string();
            pieces.push(cut);
        }
        current = rest;
    }
    if !current.is_empty() || pieces.is_empty() {
        pieces.push(current);
    }
    let mut rows = vec![(0, lead)];
    for (n, text) in pieces.into_iter().enumerate() {
        let run = Run {
            text,
            rgb: body,
            name: None,
        };
        if n == 0 {
            rows[0].1.push(run);
        } else {
            rows.push((indent, vec![run]));
        }
    }
    rows
}

fn label_text(destination: &ChatDestination) -> String {
    match destination {
        ChatDestination::All => crate::i18n::tr("VERA:ChatBoxToAll"),
        ChatDestination::Allied => crate::i18n::tr("VERA:ChatBoxToAllied"),
        ChatDestination::Player(name) => {
            crate::i18n::tr("VERA:ChatBoxToPlayer").replace("{name}", name)
        }
        ChatDestination::NoPartner => crate::i18n::tr("VERA:ChatBoxNoPartnerLabel"),
        ChatDestination::ReadOnly => crate::i18n::tr("VERA:ChatBoxReadOnlyLabel"),
    }
}

fn draw_input(
    pen: &Pen<'_>,
    chat_box: &ChatBox,
    layout: &ChatBoxLayout,
    typed: Option<(&str, Option<&str>)>,
    hud: &mut TextHud,
) {
    let input = layout.input;
    let top = BoxRect::new(input.x, input.y, input.w, 1);
    pen.fill(hud, top, [0.4, 0.2, 0.2], 0.8, DEPTH_MARK);
    let y = input.y + 3;
    let x = input.x + 4;
    let Some((text, composition)) = typed.filter(|_| chat_box.focused()) else {
        pen.text(hud, x, y, &crate::i18n::tr("VERA:ChatBoxHint"), HINT_RGB);
        return;
    };
    let destination = chat_box.label();
    let color = match &destination {
        ChatDestination::All => ChatTab::All.accent(),
        ChatDestination::Allied => ChatTab::Allied.accent(),
        ChatDestination::Player(_) => ChatTab::Pm.accent(),
        ChatDestination::NoPartner | ChatDestination::ReadOnly => HINT_RGB,
    };
    let label = label_text(&destination);
    pen.text(hud, x, y, &label, color);
    if destination == ChatDestination::ReadOnly {
        return;
    }
    let mut x = x + pen.font.text_width(&label) as i32 + 6;
    // Show the end of a long line: the part nearest the cursor.
    let room = input.x + input.w - 4 - x;
    let mut shown = text.to_string();
    while pen.font.text_width(&shown) as i32 > room - 24 && !shown.is_empty() {
        shown.remove(0);
    }
    pen.text(hud, x, y, &shown, [1.0; 3]);
    x += pen.font.text_width(&shown) as i32;
    if let Some(composition) = composition {
        let rgb = crate::app::types::COMPOSITION_RGB.map(|c| f32::from(c) / 255.0);
        pen.text(hud, x, y, composition, rgb);
        x += pen.font.text_width(composition) as i32;
    }
    pen.text(hud, x, y, "_", [1.0; 3]);
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn font() -> BitFont {
        let glyphs: Vec<(u16, u32)> = (32u16..127).map(|c| (c, 6)).collect();
        crate::render::bit_font::tests::make_test_font(&glyphs, 4)
    }

    fn line(text: &str) -> ChatLine {
        ChatLine {
            kind: ChatLineKind::Public,
            sender: Some("Ann".into()),
            text: text.into(),
            rgb: [1.0, 0.0, 0.0],
            clock_min: 9 * 60 + 5,
        }
    }

    fn row_text(row: &(i32, Vec<Run>)) -> String {
        row.1.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn a_line_starts_with_its_stamp_and_a_clickable_name() {
        let rows = wrap_line(&font(), &line("hi"), 400);
        assert_eq!(rows.len(), 1);
        assert_eq!(row_text(&rows[0]), "09:05 Ann: hi");
        assert_eq!(rows[0].1[1].name.as_deref(), Some("Ann"));
    }

    #[test]
    fn a_long_line_wraps_under_the_name_by_words() {
        let font = font();
        let rows = wrap_line(&font, &line("one two three four five six seven"), 120);
        assert!(rows.len() > 1);
        let indent = font.text_width("09:05 ") as i32;
        for row in &rows[1..] {
            assert_eq!(row.0, indent);
            assert!(font.text_width(row_text(row).trim_end()) as i32 <= 120 - indent);
        }
        let all: String = rows.iter().map(row_text).collect::<Vec<_>>().join("");
        assert_eq!(all, "09:05 Ann: one two three four five six seven");
    }

    #[test]
    fn the_box_paints_only_its_tab_lines_and_keeps_names_for_clicks() {
        let font = font();
        let mut chat_box = ChatBox::new();
        chat_box.push(line("hello"));
        chat_box.open(None);
        let mut hud = TextHud::default();
        hud.begin();
        let drawn = draw_chat_box(
            &font,
            &chat_box,
            BoxRect::new(0, 0, 800, 600),
            Some(("typing", None)),
            0,
            [0.0; 2],
            &mut hud,
        );
        hud.finish(&font);
        assert!(hud.glyphs().count() > 0);
        assert!(drawn.layout.full);
        assert_eq!(drawn.names.len(), 1);
        assert_eq!(drawn.names[0].1, "Ann");
        assert!(
            drawn
                .layout
                .log
                .contains(drawn.names[0].0.x, drawn.names[0].0.y)
        );
    }
}
