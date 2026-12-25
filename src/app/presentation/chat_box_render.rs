//! The experimental in-match chat box (`[VERA] ChatBox=yes`), drawn into
//! the message HUD at the battlefield's bottom-left corner
//! (`Layer::Presentation`), in the look of the browser build's match chat
//! panel: closed, the recent lines with no backing over the Chat button and
//! the prompt; open, framed tabs and a history on a dark backing; typing, a
//! gold-bordered line. The box's state and layout live in
//! [`crate::ui::chat_box`]; this file only paints them.

use crate::app::presentation::text_hud::{TextHud, rgb};
use crate::render::bit_font::BitFont;
use crate::ui::chat_box::{
    ALLIES_RGB, BACKING_RGB, BORDER_ALPHA, BoxRect, CHAT_BOX_BAR_W, CHAT_BOX_RECENT_LINES, ChatBox, ChatBoxLayout,
    ChatBoxMetrics, ChatDestination, ChatLine, ChatLineKind, ChatTab, GOLD_RGB,
    HISTORY_BACKING_ALPHA, NameAction, NameMenuLayout, ScrollBar, PROMPT_BORDER_ALPHA, TEXT_RGB, TIME_RGB, TYPING_BACKING_ALPHA,
    TYPING_BORDER_RGB, WHISPER_RGB,
};

const WHITE: [f32; 3] = [1.0; 3];
/// The shell's drop-down list (`frontend::skirmish_shell_render`), whose look
/// the menu on a player's name has: its backing, its two bevel tones
/// (`0x00C5BEA7`, `0x00807A68`), the row under the cursor (`0x00AC4604`) and
/// its text.
const MENU_BACKING: [f32; 3] = [0.015, 0.024, 0.018];
const MENU_LIGHT: [f32; 3] = [0xA7 as f32 / 255.0, 0xBE as f32 / 255.0, 0xC5 as f32 / 255.0];
const MENU_DARK: [f32; 3] = [0x68 as f32 / 255.0, 0x7A as f32 / 255.0, 0x80 as f32 / 255.0];
const MENU_ROW: [f32; 3] = [1.0, 0.0, 0.0];
const MENU_TEXT: [f32; 3] = [1.0, 1.0, 0.0];
/// The unread dot's side, and the room the label leaves it.
const DOT: i32 = 4;
const DOT_ROOM: i32 = DOT + 3;

const DEPTH_BACK: f32 = 0.000_24;
/// The open menu's backing, over the log's.
const DEPTH_MENU: f32 = 0.000_235;
/// The scrollbar, over the log's backing and under an open menu.
const DEPTH_BAR: f32 = 0.000_238;
const DEPTH_THUMB: f32 = 0.000_237;
const DEPTH_MARK: f32 = 0.000_23;
const DEPTH_SHADOW: f32 = 0.000_221;
const DEPTH_TEXT: f32 = 0.000_22;

/// How many lines the history wraps for the first time in one frame, newest
/// first. A full log opened at once spreads over some frames: until then its
/// older lines count as one row each, which only the scrollbar shows.
const COUNT_PER_FRAME: usize = 24;

/// What the box drew this frame: its layout and the names in its log, for
/// clicks ([`ChatBox::set_drawn`]).
pub(crate) struct ChatBoxDrawn {
    pub layout: ChatBoxLayout,
    pub names: Vec<(BoxRect, String)>,
    /// The rows of lines wrapped for the first time ([`ChatBox::set_rows`]).
    pub counted: CountedRows,
}

/// Lines' places in the box and the rows each wraps to, for a width and font.
#[derive(Default)]
pub(crate) struct CountedRows {
    pub key: [i32; 3],
    pub rows: Vec<(usize, usize)>,
}

/// One coloured run of a log row; `name` makes it clickable.
struct Run {
    text: String,
    rgb: [f32; 3],
    name: Option<String>,
}

fn tab_name(tab: ChatTab) -> String {
    crate::i18n::tr(match tab {
        ChatTab::All => "VERA:ChatTabAll",
        ChatTab::Allied => "VERA:ChatTabAllied",
        ChatTab::Pm => "VERA:ChatTabPm",
        ChatTab::System => "VERA:ChatTabSystem",
    })
}

/// An entry's text in the menu open on a player's name.
fn menu_entry(chat_box: &ChatBox, action: NameAction) -> String {
    let muted = chat_box
        .menu_name()
        .is_some_and(|name| chat_box.is_muted(name));
    crate::i18n::tr(match action {
        NameAction::Message => "VERA:ChatBoxMenuMessage",
        NameAction::Mute if muted => "VERA:ChatBoxMenuUnmute",
        NameAction::Mute => "VERA:ChatBoxMenuMute",
        NameAction::AddFriend => "VERA:ChatBoxMenuAddFriend",
    })
}

fn button_name(chat_box: &ChatBox) -> String {
    crate::i18n::tr(if chat_box.can_type() {
        "VERA:ChatBoxChat"
    } else {
        "VERA:ChatBoxMessages"
    })
}

/// The text sizes the box's layout takes from `font`.
fn metrics(font: &BitFont, chat_box: &ChatBox) -> ChatBoxMetrics {
    let width = |text: &str| font.text_width(text) as i32;
    ChatBoxMetrics {
        line_height: font.cell_height().ceil() as i32 + 2,
        button_text: width(&button_name(chat_box)),
        tab_text: ChatTab::ALL.map(|tab| {
            let dot = if chat_box.unread(tab) > 0 { DOT_ROOM } else { 0 };
            width(&tab_name(tab)) + dot
        }),
        menu_text: chat_box.menu_name().map_or(0, |name| {
            width(name)
                .max(width(&menu_entry(chat_box, NameAction::Message)))
                .max(width(&menu_entry(chat_box, NameAction::Mute)))
                .max(width(&menu_entry(chat_box, NameAction::AddFriend)))
        }),
    }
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
    let mut layout = chat_box.layout(tactical, metrics(font, chat_box), now_ms);
    let mut names = Vec::new();
    if layout.alpha <= 0.0 {
        return ChatBoxDrawn {
            layout,
            names,
            counted: CountedRows::default(),
        };
    }
    let pen = Pen {
        font,
        camera,
        alpha: layout.alpha,
    };
    let line_height = layout.line_height;

    let mut counted = CountedRows::default();
    let rows = if layout.full {
        history_rows(font, chat_box, &mut layout, &mut counted)
    } else {
        recent_rows(font, chat_box, &layout, now_ms)
    };
    if layout.full {
        draw_tabs(&pen, chat_box, &layout, hud);
        pen.panel(hud, layout.log, HISTORY_BACKING_ALPHA, WHITE, BORDER_ALPHA);
        if let Some(bar) = &layout.bar {
            draw_scroll_bar(&pen, bar, chat_box.dragging(), hud);
        }
    } else {
        layout.fit_rows(rows.len());
    }
    let pad = if layout.full { 4 } else { 0 };
    let mut y = layout.log.y + layout.log.h - pad - line_height * rows.len() as i32;
    for row in &rows {
        let mut x = layout.log.x + 4 + row.0;
        for run in &row.1 {
            let width = font.text_width(&run.text) as i32;
            // All text draws over all fills, so none goes under the menu.
            let under = layout
                .menu
                .map(|menu| menu.frame)
                .filter(|menu| y < menu.y + menu.h && y + line_height > menu.y);
            match under {
                Some(menu) => {
                    for (at, text) in text_beside(font, &run.text, x, menu) {
                        pen.text(hud, at, y + 1, &text, run.rgb);
                    }
                }
                None => pen.text(hud, x, y + 1, &run.text, run.rgb),
            }
            if let Some(name) = &run.name {
                names.push((BoxRect::new(x, y, width, line_height), name.clone()));
            }
            x += width;
        }
        y += line_height;
    }

    if let Some(menu) = &layout.menu {
        draw_name_menu(&pen, chat_box, menu, hud);
    }
    draw_bottom_row(&pen, chat_box, &layout, typed, hud);
    ChatBoxDrawn {
        layout,
        names,
        counted,
    }
}

/// The history's scrollbar: a faint track and its thumb, brighter while held.
fn draw_scroll_bar(pen: &Pen<'_>, bar: &ScrollBar, held: bool, hud: &mut TextHud) {
    let ScrollBar { track, thumb, .. } = *bar;
    pen.fill(hud, track, WHITE, 0.08, DEPTH_BAR);
    let inner = BoxRect::new(thumb.x + 2, thumb.y + 1, thumb.w - 4, thumb.h - 2);
    let alpha = if held { 0.95 } else { 0.55 };
    pen.fill(hud, inner, WHITE, alpha, DEPTH_THUMB);
}

/// The parts of `text`, drawn from `x`, that lie wholly left and right of
/// `menu`, each with where it starts.
fn text_beside(font: &BitFont, text: &str, x: i32, menu: BoxRect) -> Vec<(i32, String)> {
    let mut left = String::new();
    let mut right: Option<(i32, String)> = None;
    let mut before = String::new();
    let mut from = x;
    for ch in text.chars() {
        before.push(ch);
        let to = x + font.text_width(&before) as i32;
        if let Some((_, rest)) = &mut right {
            rest.push(ch);
        } else if to <= menu.x {
            left.push(ch);
        } else if from >= menu.x + menu.w && to > from {
            // A mark with no width of its own stays with its letter.
            right = Some((from, ch.to_string()));
        }
        from = to;
    }
    let left = (!left.is_empty()).then_some((x, left));
    left.into_iter().chain(right).collect()
}

/// The menu on a player's name, in the look of the shell's drop-down lists:
/// the name over its entries, the one under the cursor lit.
fn draw_name_menu(pen: &Pen<'_>, chat_box: &ChatBox, menu: &NameMenuLayout, hud: &mut TextHud) {
    let frame = menu.frame;
    pen.fill(hud, frame, MENU_BACKING, 1.0, DEPTH_MENU);
    let inner = BoxRect::new(frame.x + 1, frame.y + 1, frame.w - 2, frame.h - 2);
    pen.bevel(hud, frame, MENU_LIGHT, MENU_DARK);
    pen.bevel(hud, inner, MENU_DARK, MENU_LIGHT);
    let name = chat_box.menu_name().unwrap_or_default();
    let x = frame.x + 8;
    pen.text(hud, x, pen.row_y(menu.title), name, TIME_RGB);
    for (action, rect) in menu.entries.into_iter().flatten() {
        if chat_box.menu_over() == Some(action) {
            pen.fill(hud, rect, MENU_ROW, 1.0, DEPTH_MARK);
        }
        let label = menu_entry(chat_box, action);
        pen.text(hud, x, pen.row_y(rect), &label, MENU_TEXT);
    }
}

struct Pen<'a> {
    font: &'a BitFont,
    camera: [f32; 2],
    /// The box's visibility, on every fill; text shows while above half.
    alpha: f32,
}

impl Pen<'_> {
    fn fill(&self, hud: &mut TextHud, rect: BoxRect, color: [f32; 3], alpha: f32, depth: f32) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let rgba = vera20k_gui::Rgba(
            (color[0] * 255.0).round() as u8,
            (color[1] * 255.0).round() as u8,
            (color[2] * 255.0).round() as u8,
            ((alpha * self.alpha).clamp(0.0, 1.0) * 255.0).round() as u8,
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

    /// A one-pixel frame around `rect`.
    fn border(&self, hud: &mut TextHud, rect: BoxRect, color: [f32; 3], alpha: f32) {
        let BoxRect { x, y, w, h } = rect;
        for edge in [
            BoxRect::new(x, y, w, 1),
            BoxRect::new(x, y + h - 1, w, 1),
            BoxRect::new(x, y + 1, 1, h - 2),
            BoxRect::new(x + w - 1, y + 1, 1, h - 2),
        ] {
            self.fill(hud, edge, color, alpha, DEPTH_MARK);
        }
    }

    /// A one-pixel frame lit from the top left.
    fn bevel(&self, hud: &mut TextHud, rect: BoxRect, top_left: [f32; 3], bottom_right: [f32; 3]) {
        let BoxRect { x, y, w, h } = rect;
        for (edge, color) in [
            (BoxRect::new(x, y, w, 1), top_left),
            (BoxRect::new(x, y + 1, 1, h - 1), top_left),
            (BoxRect::new(x, y + h - 1, w, 1), bottom_right),
            (BoxRect::new(x + w - 1, y + 1, 1, h - 2), bottom_right),
        ] {
            self.fill(hud, edge, color, 1.0, DEPTH_MARK);
        }
    }

    /// A dark backing with a frame.
    fn panel(
        &self,
        hud: &mut TextHud,
        rect: BoxRect,
        backing: f32,
        border: [f32; 3],
        border_alpha: f32,
    ) {
        self.fill(hud, rect, BACKING_RGB, backing, DEPTH_BACK);
        self.border(hud, rect, border, border_alpha);
    }

    /// `text` with a one-pixel shadow, so it reads over any ground.
    fn text(&self, hud: &mut TextHud, x: i32, y: i32, text: &str, color: [f32; 3]) {
        if text.is_empty() || self.alpha < 0.5 {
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

    /// `text` centred in `rect`.
    fn centred(&self, hud: &mut TextHud, rect: BoxRect, text: &str, color: [f32; 3]) -> i32 {
        let width = self.font.text_width(text) as i32;
        let x = rect.x + (rect.w - width) / 2;
        self.text(hud, x, self.row_y(rect), text, color);
        x + width
    }

    /// The text's top in a bar `rect`.
    fn row_y(&self, rect: BoxRect) -> i32 {
        rect.y + (rect.h - self.font.cell_height().ceil() as i32) / 2
    }
}

/// The tabs, each its own box: the selected one in gold on a darker backing, one with unread lines with a
/// gold dot after its name.
fn draw_tabs(pen: &Pen<'_>, chat_box: &ChatBox, layout: &ChatBoxLayout, hud: &mut TextHud) {
    let Some(tabs) = layout.tabs else {
        return;
    };
    for (tab, rect) in ChatTab::ALL.into_iter().zip(tabs) {
        let active = chat_box.tab() == tab;
        let backing = if active { HISTORY_BACKING_ALPHA } else { 0.5 };
        pen.panel(hud, rect, backing, WHITE, BORDER_ALPHA);
        let unread = chat_box.unread(tab) > 0 && !active;
        let label = tab_name(tab);
        let width = pen.font.text_width(&label) as i32 + if unread { DOT_ROOM } else { 0 };
        let x = rect.x + (rect.w - width) / 2;
        let y = pen.row_y(rect);
        pen.text(hud, x, y, &label, if active { GOLD_RGB } else { TEXT_RGB });
        if unread {
            let dot_x = x + pen.font.text_width(&label) as i32 + 2;
            pen.fill(
                hud,
                BoxRect::new(dot_x, y, DOT, DOT),
                GOLD_RGB,
                1.0,
                DEPTH_TEXT,
            );
        }
    }
}

/// The open box's rows in view, oldest first, each its indent and runs: its
/// tab's newest, as many as the log holds, or those as far above them as it is
/// scrolled. Puts the scrollbar in `layout`, which has room of its own, so
/// lines wrap the same with and without it.
fn history_rows(
    font: &BitFont,
    chat_box: &ChatBox,
    layout: &mut ChatBoxLayout,
    counted: &mut CountedRows,
) -> Vec<(i32, Vec<Run>)> {
    let width = layout.log.w - 8 - CHAT_BOX_BAR_W;
    // The font may change with a setting; its size and a sample tell.
    let sample = font.text_width("Mail 0123 gW") as i32;
    counted.key = [width, layout.line_height, sample];
    let mut lines = chat_box.counted_lines(chat_box.tab(), counted.key);
    for (at, line, rows) in lines.iter_mut().rev().filter(|(_, _, rows)| *rows == 0) {
        if counted.rows.len() < COUNT_PER_FRAME {
            *rows = wrap_line(font, line, width).len().max(1);
            counted.rows.push((*at, *rows));
        } else {
            *rows = 1;
        }
    }
    let mut scroll = chat_box.scroll();
    if scroll > 0 {
        // They came below the rows being read, which stay in place.
        let fresh = lines.iter().rev().take(chat_box.fresh());
        scroll += fresh.map(|(_, _, rows)| rows).sum::<usize>();
    }
    layout.set_history(lines.iter().map(|(_, _, rows)| rows).sum(), scroll);

    let mut shown: Vec<(i32, Vec<Run>)> = Vec::new();
    // Rows below the log still to skip.
    let mut below = layout.scroll;
    for (_, line, rows) in lines.iter().rev() {
        if below >= *rows {
            below -= rows;
            continue;
        }
        let mut wrapped = wrap_line(font, line, width);
        wrapped.truncate(wrapped.len().saturating_sub(below));
        below = 0;
        wrapped.append(&mut shown);
        shown = wrapped;
        if shown.len() >= layout.lines {
            break;
        }
    }
    let extra = shown.len().saturating_sub(layout.lines);
    shown.drain(..extra);
    shown
}

/// The closed box's rows, oldest first, each its indent and runs: its recent
/// lines, each whole or not at all.
fn recent_rows(
    font: &BitFont,
    chat_box: &ChatBox,
    layout: &ChatBoxLayout,
    now_ms: u64,
) -> Vec<(i32, Vec<Run>)> {
    let width = layout.log.w - 8;
    let lines = chat_box.recent_lines(now_ms, CHAT_BOX_RECENT_LINES);
    let mut rows: Vec<(i32, Vec<Run>)> = Vec::new();
    for line in lines.iter().rev() {
        let mut wrapped = wrap_line(font, line, width);
        if rows.is_empty() {
            // The newest line always shows, from its start and name.
            wrapped.truncate(layout.lines);
        } else if rows.len() + wrapped.len() > CHAT_BOX_RECENT_LINES.min(layout.lines) {
            break;
        }
        wrapped.append(&mut rows);
        rows = wrapped;
    }
    rows
}

/// A line's lead runs and its text's colour: the grey time, then
/// `[Allies] ` in green and the name in the player's colour; a whisper all
/// violet with the name in brackets; a game line all gold with no name.
fn line_runs(line: &ChatLine) -> (Vec<Run>, [f32; 3]) {
    let mut runs = vec![Run {
        text: format!("{} ", line.stamp()),
        rgb: TIME_RGB,
        name: None,
    }];
    let pm = |key: &str, name: &str| {
        Run {
            text: format!("{} ", crate::i18n::tr(key).replace("{name}", name)),
            rgb: WHISPER_RGB,
            name: Some(name.to_string()),
        }
    };
    let body = match &line.kind {
        ChatLineKind::System => {
            if let Some(name) = &line.sender {
                runs.push(Run {
                    text: format!("{name}: "),
                    rgb: GOLD_RGB,
                    name: None,
                });
            }
            GOLD_RGB
        }
        ChatLineKind::PmFrom | ChatLineKind::PmTranslation => {
            runs.push(pm("VERA:ChatBoxTagPm", line.sender.as_deref().unwrap_or("")));
            WHISPER_RGB
        }
        ChatLineKind::PmTo { to } => {
            runs.push(pm("VERA:ChatBoxTagPmTo", to));
            WHISPER_RGB
        }
        ChatLineKind::Public | ChatLineKind::Allied => {
            if line.kind == ChatLineKind::Allied {
                runs.push(Run {
                    text: format!("{} ", crate::i18n::tr("VERA:ChatBoxTagAllied")),
                    rgb: ALLIES_RGB,
                    name: None,
                });
            }
            if let Some(name) = &line.sender {
                runs.push(Run {
                    text: format!("{name}: "),
                    rgb: line.rgb,
                    name: Some(name.clone()),
                });
            }
            TEXT_RGB
        }
    };
    (runs, body)
}

/// One log line as rows: the time, tag and name lead the first; the text
/// fills the rest and wraps under the name, a word at a time where it can.
/// A word no row holds, such as a whole line of Thai or Chinese, breaks
/// where each row ends, from the row it starts on.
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
    let full_room = (width - indent).max(1);
    let mut room = (width - lead_width).max(1);
    let mut current = String::new();
    for word in line.text.split_inclusive(' ') {
        let candidate = format!("{current}{word}");
        if fits(candidate.trim_end(), room) {
            current = candidate;
            continue;
        }
        if fits(word.trim_end(), full_room) {
            pieces.push(std::mem::replace(&mut current, word.to_string()));
            room = full_room;
            continue;
        }
        let mut rest = candidate;
        while !fits(rest.trim_end(), room) && rest.chars().count() > 1 {
            let mut cut = String::new();
            for ch in rest.chars() {
                let mut next = cut.clone();
                next.push(ch);
                // A whole row holds one letter, however wide.
                if !fits(next.trim_end(), room) && (room < full_room || !cut.is_empty()) {
                    break;
                }
                cut = next;
            }
            rest = rest[cut.len()..].to_string();
            pieces.push(cut);
            room = full_room;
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
        ChatDestination::Mute { on: true, .. } => crate::i18n::tr("VERA:ChatBoxToMute"),
        ChatDestination::Mute { on: false, .. } => crate::i18n::tr("VERA:ChatBoxToUnmute"),
        ChatDestination::NoPartner => crate::i18n::tr("VERA:ChatBoxNoPartnerLabel"),
        ChatDestination::ReadOnly => crate::i18n::tr("VERA:ChatBoxReadOnlyLabel"),
    }
}

fn label_color(destination: &ChatDestination) -> [f32; 3] {
    match destination {
        ChatDestination::All | ChatDestination::Allied => ALLIES_RGB,
        ChatDestination::Player(_) => WHISPER_RGB,
        ChatDestination::Mute { .. }
        | ChatDestination::NoPartner
        | ChatDestination::ReadOnly => TIME_RGB,
    }
}

/// The bottom row, which never moves: the Chat button, and the prompt or,
/// while typing, the gold-bordered input with its target.
fn draw_bottom_row(
    pen: &Pen<'_>,
    chat_box: &ChatBox,
    layout: &ChatBoxLayout,
    typed: Option<(&str, Option<&str>)>,
    hud: &mut TextHud,
) {
    let button_border = if chat_box.pinned() { GOLD_RGB } else { WHITE };
    let button_alpha = if chat_box.pinned() { 0.6 } else { BORDER_ALPHA };
    pen.panel(hud, layout.button, HISTORY_BACKING_ALPHA, button_border, button_alpha);
    pen.centred(hud, layout.button, &button_name(chat_box), TEXT_RGB);

    let input = layout.input;
    let y = pen.row_y(input);
    let x = input.x + 6;
    let Some((text, composition)) = typed.filter(|_| chat_box.focused()) else {
        if !chat_box.can_type() {
            pen.panel(hud, input, 0.35, WHITE, PROMPT_BORDER_ALPHA);
            return;
        }
        pen.panel(hud, input, 0.5, WHITE, PROMPT_BORDER_ALPHA);
        let destination = chat_box.label();
        let label = label_text(&destination);
        pen.text(hud, x, y, &label, label_color(&destination));
        let after = x + pen.font.text_width(&label) as i32 + 6;
        pen.text(hud, after, y, &crate::i18n::tr("VERA:ChatBoxHint"), TEXT_RGB);
        return;
    };
    pen.panel(hud, input, TYPING_BACKING_ALPHA, TYPING_BORDER_RGB, 1.0);
    let destination = chat_box.label();
    let label = label_text(&destination);
    pen.text(hud, x, y, &label, label_color(&destination));
    if destination == ChatDestination::ReadOnly {
        return;
    }
    let mut x = x + pen.font.text_width(&label) as i32 + 6;
    // Show the end of a long line: the part nearest the cursor.
    let room = input.x + input.w - 6 - x;
    let mut shown = text.to_string();
    while pen.font.text_width(&shown) as i32 > room - 12 && !shown.is_empty() {
        shown.remove(0);
    }
    pen.text(hud, x, y, &shown, TEXT_RGB);
    x += pen.font.text_width(&shown) as i32;
    if let Some(composition) = composition {
        let rgb = crate::app::types::COMPOSITION_RGB.map(|c| f32::from(c) / 255.0);
        pen.text(hud, x, y, composition, rgb);
        x += pen.font.text_width(composition) as i32;
    }
    pen.fill(
        hud,
        BoxRect::new(x + 1, y, 1, pen.font.cell_height().ceil() as i32),
        TEXT_RGB,
        1.0,
        DEPTH_TEXT,
    );
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn font() -> BitFont {
        let glyphs: Vec<(u16, u32)> = (32u16..127).map(|c| (c, 6)).collect();
        crate::render::bit_font::tests::make_test_font(&glyphs, 4)
    }

    fn line(kind: ChatLineKind, sender: Option<&str>, text: &str) -> ChatLine {
        ChatLine {
            kind,
            sender: sender.map(Into::into),
            text: text.into(),
            rgb: [1.0, 0.0, 0.0],
            clock_min: 9 * 60 + 5,
        }
    }

    fn row_text(row: &(i32, Vec<Run>)) -> String {
        row.1.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn a_line_starts_with_its_time_and_a_clickable_name_in_the_player_colour() {
        let rows = wrap_line(&font(), &line(ChatLineKind::Public, Some("Ann"), "hi"), 400);
        assert_eq!(rows.len(), 1);
        assert_eq!(row_text(&rows[0]), "09:05 Ann: hi");
        assert_eq!(rows[0].1[0].rgb, TIME_RGB);
        assert_eq!(rows[0].1[1].name.as_deref(), Some("Ann"));
        assert_eq!(rows[0].1[1].rgb, [1.0, 0.0, 0.0]);
        assert_eq!(rows[0].1[2].rgb, TEXT_RGB);
    }

    #[test]
    fn allied_whisper_and_game_lines_take_their_marks() {
        let font = font();
        let allied = wrap_line(&font, &line(ChatLineKind::Allied, Some("Ann"), "go"), 400);
        assert_eq!(allied[0].1[1].rgb, ALLIES_RGB);
        assert!(row_text(&allied[0]).contains("Ann: go"));
        let pm = wrap_line(&font, &line(ChatLineKind::PmFrom, Some("Bob"), "hey"), 400);
        assert!(pm[0].1[1..].iter().all(|run| run.rgb == WHISPER_RGB));
        assert_eq!(pm[0].1[1].name.as_deref(), Some("Bob"));
        let system = wrap_line(&font, &line(ChatLineKind::System, None, "Bob left"), 400);
        assert_eq!(row_text(&system[0]), "09:05 Bob left");
        assert_eq!(system[0].1[1].rgb, GOLD_RGB);
    }

    #[test]
    fn a_long_line_wraps_under_the_name_by_words() {
        let font = font();
        let rows = wrap_line(
            &font,
            &line(
                ChatLineKind::Public,
                Some("Ann"),
                "one two three four five six seven",
            ),
            120,
        );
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
    fn a_text_without_spaces_starts_beside_the_name() {
        let font = font();
        let text = "x".repeat(60);
        let rows = wrap_line(&font, &line(ChatLineKind::Public, Some("Ann"), &text), 200);
        assert!(row_text(&rows[0]).starts_with("09:05 Ann: xxx"));
        for row in &rows {
            assert!(row.0 + font.text_width(&row_text(row)) as i32 <= 200);
        }
        let all: String = rows.iter().map(row_text).collect();
        assert_eq!(all, format!("09:05 Ann: {text}"));
    }

    #[test]
    fn a_name_as_wide_as_the_box_has_its_row_alone() {
        let name = "A name as long as they come";
        let rows = wrap_line(&font(), &line(ChatLineKind::Public, Some(name), "hi"), 150);
        assert_eq!(row_text(&rows[0]), format!("09:05 {name}: "));
        assert_eq!(row_text(&rows[1]), "hi");
    }

    /// The closed box's rows on a common battlefield.
    fn closed_rows(chat_box: &ChatBox) -> Vec<String> {
        let font = font();
        let field = BoxRect::new(0, 0, 800, 600);
        let layout = chat_box.layout(field, metrics(&font, chat_box), 0);
        assert!(!layout.full);
        recent_rows(&font, chat_box, &layout, 0)
            .iter()
            .map(row_text)
            .collect()
    }

    /// Chat that takes two rows of the box.
    const TWO_ROWS: &str =
        "we go in from the north as soon as your tanks get there, so wait for me at the bridge ok";

    #[test]
    fn the_closed_box_shows_a_long_line_from_its_name_to_its_end() {
        let mut chat_box = ChatBox::new();
        chat_box.push(line(ChatLineKind::Public, Some("Bob"), "gg"), 0);
        chat_box.push(line(ChatLineKind::Public, Some("Ann"), TWO_ROWS), 0);
        let rows = closed_rows(&chat_box);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], "09:05 Bob: gg");
        assert_eq!(rows[1..].concat(), format!("09:05 Ann: {TWO_ROWS}"));
    }

    #[test]
    fn a_line_with_no_room_left_in_the_closed_box_is_dropped_whole() {
        let mut chat_box = ChatBox::new();
        for name in ["Bob", "Ann", "Cat"] {
            chat_box.push(line(ChatLineKind::Public, Some(name), TWO_ROWS), 0);
        }
        let rows = closed_rows(&chat_box);
        assert_eq!(rows.len(), 4, "three lines would take six rows");
        assert!(rows[0].starts_with("09:05 Ann: "));
        assert!(rows[2].starts_with("09:05 Cat: "));
    }

    #[test]
    fn a_text_longer_than_the_closed_box_keeps_its_start() {
        let mut chat_box = ChatBox::new();
        let briefing = "Commander, the enemy has moved. ".repeat(40);
        chat_box.push(line(ChatLineKind::System, None, &briefing), 0);
        let rows = closed_rows(&chat_box);
        assert_eq!(rows.len(), crate::ui::chat_box::CHAT_BOX_HISTORY_LINES);
        assert!(rows[0].starts_with("09:05 Commander, "));
    }

    #[test]
    fn the_closed_box_is_as_high_as_its_rows() {
        let font = font();
        let mut chat_box = ChatBox::new();
        chat_box.push(line(ChatLineKind::Public, Some("Ann"), TWO_ROWS), 0);
        let mut hud = TextHud::default();
        hud.begin();
        let drawn = draw_chat_box(
            &font,
            &chat_box,
            BoxRect::new(0, 0, 800, 600),
            None,
            0,
            [0.0; 2],
            &mut hud,
        );
        hud.finish(&font);
        let layout = drawn.layout;
        assert_eq!(layout.lines, 2);
        assert_eq!(layout.log.h, 2 * layout.line_height);
        assert_eq!(layout.frame.y, layout.log.y);
        assert!(layout.log.y + layout.log.h <= layout.button.y);
        assert_eq!(drawn.names[0].0.y, layout.log.y, "its name comes first");
    }

    #[test]
    fn the_open_box_paints_its_tab_lines_and_keeps_names_for_clicks() {
        let font = font();
        let mut chat_box = ChatBox::new();
        chat_box.set_modes(true, false);
        chat_box.push(line(ChatLineKind::Public, Some("Ann"), "hello"), 0);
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

    /// The pinned box as drawn on a common battlefield: its layout and the
    /// text of its log's rows.
    fn open_rows(chat_box: &mut ChatBox) -> (ChatBoxLayout, Vec<String>) {
        let font = font();
        let field = BoxRect::new(0, 0, 800, 600);
        let mut layout = chat_box.layout(field, metrics(&font, chat_box), 0);
        let rows = history_rows(&font, chat_box, &mut layout, &mut CountedRows::default());
        let mut hud = TextHud::default();
        hud.begin();
        let drawn = draw_chat_box(&font, chat_box, field, None, 0, [0.0; 2], &mut hud);
        hud.finish(&font);
        chat_box.set_rows(drawn.counted.key, &drawn.counted.rows);
        chat_box.set_drawn(drawn.layout, drawn.names);
        (drawn.layout, rows.iter().map(row_text).collect())
    }

    #[test]
    fn the_scrolled_history_stays_in_place_as_wrapped_lines_arrive() {
        let mut chat_box = ChatBox::new();
        chat_box.toggle_pinned(0);
        for n in 0..12 {
            chat_box.push(line(ChatLineKind::Public, Some("Ann"), &format!("no {n}")), 0);
        }
        let (layout, newest) = open_rows(&mut chat_box);
        assert_eq!(layout.scroll, 0);
        assert!(layout.bar.is_some());
        assert_eq!(newest.last().unwrap(), "09:05 Ann: no 11");
        chat_box.turn_wheel(1.0);
        let (layout, read) = open_rows(&mut chat_box);
        assert_eq!(layout.scroll, 3);
        assert_eq!(read.last().unwrap(), "09:05 Ann: no 8");
        chat_box.push(line(ChatLineKind::Public, Some("Bob"), TWO_ROWS), 0);
        chat_box.push(line(ChatLineKind::Public, Some("Bob"), "gg"), 0);
        let (layout, after) = open_rows(&mut chat_box);
        assert_eq!(layout.scroll, 3 + 2 + 1);
        assert_eq!(after, read);
        assert_eq!(open_rows(&mut chat_box).1, read, "and in the next frame");
        chat_box.turn_wheel(90.0);
        let (layout, oldest) = open_rows(&mut chat_box);
        assert_eq!(oldest.len(), layout.lines, "the log stays full");
        assert_eq!(oldest[0], "09:05 Ann: no 0");
        chat_box.turn_wheel(-90.0);
        assert_eq!(open_rows(&mut chat_box).1.last().unwrap(), "09:05 Bob: gg");
    }

    #[test]
    fn the_bar_counts_wrapped_rows_and_each_line_wraps_once() {
        let mut chat_box = ChatBox::new();
        chat_box.toggle_pinned(0);
        for _ in 0..10 {
            chat_box.push(line(ChatLineKind::Public, Some("Bob"), TWO_ROWS), 0);
        }
        let (layout, _) = open_rows(&mut chat_box);
        assert_eq!(layout.bar.unwrap().most, 20 - layout.lines);
        chat_box.push(line(ChatLineKind::Public, Some("Bob"), "gg"), 0);
        let (font, field) = (font(), BoxRect::new(0, 0, 800, 600));
        let mut layout = chat_box.layout(field, metrics(&font, &chat_box), 0);
        let mut counted = CountedRows::default();
        history_rows(&font, &chat_box, &mut layout, &mut counted);
        assert_eq!(counted.rows, [(10, 1)], "only the new line is counted");
        assert_eq!(layout.bar.unwrap().most, 21 - layout.lines);
    }

    #[test]
    fn a_long_history_is_counted_over_several_frames() {
        let mut chat_box = ChatBox::new();
        chat_box.toggle_pinned(0);
        for _ in 0..60 {
            chat_box.push(line(ChatLineKind::Public, Some("Bob"), TWO_ROWS), 0);
        }
        let most = |layout: ChatBoxLayout| layout.bar.unwrap().most + layout.lines;
        let (layout, first) = open_rows(&mut chat_box);
        assert_eq!(first.len(), layout.lines, "what shows is whole at once");
        assert_eq!(most(layout), 60 + 24);
        assert_eq!(most(open_rows(&mut chat_box).0), 60 + 48);
        let (layout, rows) = open_rows(&mut chat_box);
        assert_eq!((most(layout), rows), (120, first));
    }

    #[test]
    fn a_history_that_fits_has_nothing_to_scroll() {
        let mut chat_box = ChatBox::new();
        chat_box.toggle_pinned(0);
        chat_box.push(line(ChatLineKind::Public, Some("Ann"), "hi"), 0);
        chat_box.turn_wheel(2.0);
        let (layout, rows) = open_rows(&mut chat_box);
        assert_eq!((layout.scroll, layout.bar), (0, None));
        assert_eq!(rows, ["09:05 Ann: hi"]);
        assert_eq!(chat_box.scroll(), 0);
    }

    #[test]
    fn text_goes_beside_an_open_menu_never_under_it() {
        let font = font();
        let text = "one two three four five six";
        let edge = |part: &str| 10 + font.text_width(part) as i32;
        let menu = BoxRect::new(edge("one two"), 0, edge("one two three") - edge("one two"), 40);
        let parts = text_beside(&font, text, 10, menu);
        assert_eq!(parts[0], (10, "one two".to_string()));
        assert_eq!(parts[1], (edge("one two three"), " four five six".to_string()));
        for (x, part) in text_beside(&font, text, 10, BoxRect::new(33, 0, 41, 40)) {
            let right = x + font.text_width(&part) as i32;
            assert!(right <= 33 || x >= 33 + 41, "{part}");
        }
        let whole = BoxRect::new(0, 0, 900, 40);
        assert!(text_beside(&font, text, 10, whole).is_empty());
    }

    #[test]
    fn a_names_menu_says_what_a_mute_would_do_and_fits_its_text() {
        let font = font();
        let mut chat_box = ChatBox::new();
        chat_box.set_modes(true, false);
        chat_box.push(line(ChatLineKind::Public, Some("Bob"), "hi"), 0);
        chat_box.open_menu("Bob", 60, 500, true);
        let mute = menu_entry(&chat_box, NameAction::Mute);
        chat_box.set_muted("Bob", true);
        assert_ne!(menu_entry(&chat_box, NameAction::Mute), mute);
        let menu = open_rows(&mut chat_box).0.menu.unwrap();
        let widest = menu_entry(&chat_box, NameAction::Message);
        assert!(menu.frame.w >= 16 + font.text_width(&widest) as i32);
    }

    #[test]
    fn the_idle_box_paints_nothing() {
        let font = font();
        let chat_box = ChatBox::new();
        let mut hud = TextHud::default();
        hud.begin();
        let drawn = draw_chat_box(
            &font,
            &chat_box,
            BoxRect::new(0, 0, 800, 600),
            None,
            0,
            [0.0; 2],
            &mut hud,
        );
        hud.finish(&font);
        assert_eq!(drawn.layout.alpha, 0.0);
        assert_eq!(hud.glyphs().count(), 0);
        assert_eq!(hud.boxes().count(), 0);
    }
}
