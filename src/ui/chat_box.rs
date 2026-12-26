//! VERA's experimental in-match chat box: the chat panel at the bottom left
//! of the match screen that the Experimental option "New chat box" turns on.
//! gamemd has no such box; with the option off the native MessageList
//! ([`crate::ui::messages`]) is the only chat. It follows the browser build's
//! match chat panel (docs: chat box design handoff, 2026-12-14).
//!
//! This is the box's model: its lines, tabs, unread marks, per-player mute,
//! the destination label, how far its history is scrolled back, the `/w`,
//! `/pm`, `/r` and `/mute` commands, and its states:
//! - closed: the lines of the last [`CHAT_BOX_FADE_MS`] with no backing, over
//!   the bottom row (the Chat button and the prompt);
//! - open: hovered, pinned, typing or with a player's menu open; the tabs and
//!   the selected tab's history on a dark backing;
//! - idle: closed with no line on show for [`CHAT_BOX_IDLE_MS`]; nothing
//!   drawn and nothing taken from the battlefield.
//!
//! Pure: the clock (`now_ms`) and the local time of day (`clock_min`) are
//! injected, and drawing, keys and sending are the app's.
//!
//! ## Dependency rules
//! - ui/ module: std only — no render/, assets/, audio/, net/.

use std::collections::{BTreeSet, VecDeque};

/// How many lines the box keeps, over all tabs; the oldest drops first.
pub const CHAT_BOX_SCROLLBACK: usize = 200;
/// How long a line shows in the closed box after it arrives.
pub const CHAT_BOX_FADE_MS: u64 = 20_000;
/// How long the closed box keeps its bottom row after its last line faded,
/// or after it was last open, before it goes idle.
pub const CHAT_BOX_IDLE_MS: u64 = 6_000;
/// How long the box takes to appear or vanish.
pub const CHAT_BOX_FADE_IN_MS: u64 = 400;
/// The rows the closed box's lines share. Its newest line alone may take
/// more, up to [`CHAT_BOX_HISTORY_LINES`].
pub const CHAT_BOX_RECENT_LINES: usize = 5;
/// The open box's history height, in rows, the same under every tab.
pub const CHAT_BOX_HISTORY_LINES: usize = 8;
/// How many rows a notch of the mouse wheel scrolls the open box's history.
pub const CHAT_BOX_WHEEL_ROWS: f32 = 3.0;
/// The open history's scrollbar: its width, and its thumb's least height.
pub const CHAT_BOX_BAR_W: i32 = 12;
const CHAT_BOX_THUMB_MIN_H: i32 = 16;
/// The box's widest width in pixels.
pub const CHAT_BOX_WIDTH: i32 = 480;

/// A tab of the box, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ChatTab {
    /// Every player's chat, allied and private lines included; no system lines.
    #[default]
    All,
    /// Chat sent to the player's team.
    Allied,
    /// The player's private messages with others in the match.
    Pm,
    /// The read-only log of system and game messages.
    System,
}

impl ChatTab {
    pub const ALL: [ChatTab; 4] = [ChatTab::All, ChatTab::Allied, ChatTab::Pm, ChatTab::System];

    pub fn index(self) -> usize {
        match self {
            ChatTab::All => 0,
            ChatTab::Allied => 1,
            ChatTab::Pm => 2,
            ChatTab::System => 3,
        }
    }

    /// Whether the input takes text on this tab.
    pub fn writable(self) -> bool {
        self != ChatTab::System
    }

    /// The tab's accent colour, on its lines and its target label.
    pub fn accent(self) -> [f32; 3] {
        match self {
            ChatTab::All => TEXT_RGB,
            ChatTab::Allied => ALLIES_RGB,
            ChatTab::Pm => WHISPER_RGB,
            ChatTab::System => GOLD_RGB,
        }
    }
}

const fn hex(value: u32) -> [f32; 3] {
    [
        ((value >> 16) & 0xFF) as f32 / 255.0,
        ((value >> 8) & 0xFF) as f32 / 255.0,
        (value & 0xFF) as f32 / 255.0,
    ]
}

/// The panel's colours (design handoff "Tokens in use").
pub const TEXT_RGB: [f32; 3] = hex(0xF0F0F0);
pub const TIME_RGB: [f32; 3] = hex(0xA8A8A8);
/// System rows, the selected tab and the unread dot.
pub const GOLD_RGB: [f32; 3] = hex(0xF2D34B);
/// Allied lines and the target label.
pub const ALLIES_RGB: [f32; 3] = hex(0x8FD18A);
pub const WHISPER_RGB: [f32; 3] = hex(0xE59CFF);
/// The typing field's border.
pub const TYPING_BORDER_RGB: [f32; 3] = hex(0xC9A227);
/// The backing of the open history and of the typing row.
pub const BACKING_RGB: [f32; 3] = hex(0x0A0A0E);
pub const HISTORY_BACKING_ALPHA: f32 = 0.72;
pub const TYPING_BACKING_ALPHA: f32 = 0.85;
pub const BORDER_ALPHA: f32 = 0.18;
pub const PROMPT_BORDER_ALPHA: f32 = 0.12;
/// Player colours by the game's colour index 0–7, lightened for the dark
/// panel.
pub const PLAYER_RGB: [[f32; 3]; 8] = [
    hex(0xF4DC4C),
    hex(0xFF5A50),
    hex(0x6A9CFF),
    hex(0x5FD35A),
    hex(0xFFA64D),
    hex(0x5ED6E0),
    hex(0xB47CFF),
    hex(0xFF8FD2),
];

/// What a line is, which decides the tabs it shows on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatLineKind {
    /// Player chat sent to everyone.
    Public,
    /// Player chat sent to allies.
    Allied,
    /// A private message the player received.
    PmFrom,
    /// A delayed translation of a PM, which must not change the reply target.
    PmTranslation,
    /// A private message the player sent to `to`.
    PmTo { to: String },
    /// A system or game message.
    System,
}

impl ChatLineKind {
    pub fn shows_on(&self, tab: ChatTab) -> bool {
        match (self, tab) {
            (ChatLineKind::System, ChatTab::System) => true,
            (ChatLineKind::System, _) => false,
            (_, ChatTab::All) => true,
            (ChatLineKind::Allied, ChatTab::Allied) => true,
            (
                ChatLineKind::PmFrom | ChatLineKind::PmTranslation | ChatLineKind::PmTo { .. },
                ChatTab::Pm,
            ) => true,
            _ => false,
        }
    }

    /// The tab whose accent marks the line, or None for plain public chat.
    pub fn accent_tab(&self) -> Option<ChatTab> {
        match self {
            ChatLineKind::Public => None,
            ChatLineKind::Allied => Some(ChatTab::Allied),
            ChatLineKind::PmFrom | ChatLineKind::PmTranslation | ChatLineKind::PmTo { .. } => {
                Some(ChatTab::Pm)
            }
            ChatLineKind::System => Some(ChatTab::System),
        }
    }
}

/// One line of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatLine {
    pub kind: ChatLineKind,
    /// The player who wrote it; None for a system line.
    pub sender: Option<String>,
    pub text: String,
    /// The sender's player colour, or the system message's colour.
    pub rgb: [f32; 3],
    /// The player's local time of day when it arrived, in minutes after
    /// midnight.
    pub clock_min: u16,
}

impl ChatLine {
    /// The grey timestamp in front of the line, `HH:MM`.
    pub fn stamp(&self) -> String {
        let min = self.clock_min % (24 * 60);
        format!("{:02}:{:02}", min / 60, min % 60)
    }
}

/// Where the line being typed goes, as the label in front of the input says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDestination {
    All,
    Allied,
    /// A private message to this player.
    Player(String),
    /// `/mute` or `/unmute`: nothing is sent, and `name` (empty while it is
    /// typed) is no longer heard, or heard again.
    Mute { name: String, on: bool },
    /// The PM tab with no one to message yet.
    NoPartner,
    /// The System tab.
    ReadOnly,
}

/// Why a typed line was not sent; the app shows it on the System tab and
/// keeps the typed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatBoxError {
    /// `/w`, `/pm` or `/mute` named no player in the match, or a reply is
    /// for one who left it.
    UnknownPlayer(String),
    /// The address could refer to more than one participant.
    AmbiguousPlayer(String),
    /// `/w` or `/pm` naming the local player.
    Yourself,
    /// `/w` or `/pm` without a name.
    MissingPlayer,
    /// `/r` with no one to reply to.
    NoReplyTarget,
    /// Plain text on the PM tab with no one messaged yet.
    NoPmPartner,
    /// `/mute` or `/unmute` without a name.
    MuteNoName,
    /// `/mute` naming the local player.
    MuteYourself,
    /// `/unmute` naming someone who is not muted.
    NotMuted(String),
    /// Text typed on the System tab.
    ReadOnly,
    /// Nothing to send after the command.
    Empty,
    /// A lobby command the match cannot carry out; sent as chat it would
    /// show others a private line.
    LobbyCommand,
    /// The match took no PM from the player, as when they are out or two
    /// players share the name.
    Refused,
}

/// A line ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSend {
    pub to: ChatDestination,
    pub text: String,
}

/// A parsed slash command at the start of the draft.
enum Command<'a> {
    Whisper(&'a str),
    Reply(&'a str),
    /// `/mute`, or `/unmute` when not `on`.
    Mute { rest: &'a str, on: bool },
}

fn command(draft: &str) -> Option<Command<'_>> {
    let rest = draft.trim_start().strip_prefix('/')?;
    // Any space ends the word: an input method types a full-width one.
    let (word, tail) = match rest.char_indices().find(|(_, c)| c.is_whitespace()) {
        Some((at, space)) => (&rest[..at], &rest[at + space.len_utf8()..]),
        None => (rest, ""),
    };
    match word.to_ascii_lowercase().as_str() {
        "w" | "whisper" | "pm" | "msg" | "tell" | "page" => Some(Command::Whisper(tail)),
        "r" | "reply" => Some(Command::Reply(tail)),
        "mute" => Some(Command::Mute {
            rest: tail,
            on: true,
        }),
        "unmute" => Some(Command::Mute {
            rest: tail,
            on: false,
        }),
        _ => None,
    }
}

/// Whether two names are one player's to the mute list, which ignores case.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The player that `rest` starts with, by the longest name followed by a
/// space or the end, ignoring case, and the text after it.
fn match_player<'a, 'p>(
    rest: &'a str,
    players: impl IntoIterator<Item = &'p str>,
) -> Option<(&'p str, &'a str)> {
    let rest = rest.trim_start();
    let mut best: Option<(&'p str, &'a str)> = None;
    for name in players {
        if name.is_empty() || rest.len() < name.len() || !rest.is_char_boundary(name.len()) {
            continue;
        }
        let (head, tail) = rest.split_at(name.len());
        if !head.eq_ignore_ascii_case(name) {
            continue;
        }
        if !(tail.is_empty() || tail.starts_with(' ')) {
            continue;
        }
        if best.is_none_or(|(found, _)| name.len() > found.len()) {
            best = Some((name, tail.strip_prefix(' ').unwrap_or(tail)));
        }
    }
    best
}

/// How a line that names no player picks the one it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyBy {
    /// `/r`: whoever sent the last PM.
    Command,
    /// Text on the PM tab: the player last messaged, or else as `/r`.
    PmTab,
}

/// The box: its log, tabs and states.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatBox {
    lines: VecDeque<ChatLine>,
    /// When each line of `lines` arrived, on the box's clock.
    arrived: VecDeque<u64>,
    tab: ChatTab,
    /// The last tab in view that takes text: where Enter types from the
    /// System tab.
    text_tab: ChatTab,
    unread: [u32; 4],
    /// Rows the open box's history is scrolled up from its newest.
    scroll: usize,
    /// The part of a row the wheel has turned so far.
    wheel: f32,
    /// Lines the scrolled history got since it was last drawn: it scrolls by
    /// their rows too, so what is being read stays in place.
    fresh: usize,
    /// How many rows each of `lines` wraps to, 0 until it is first drawn, for
    /// the width and font of `rows_key`.
    rows: VecDeque<u16>,
    rows_key: [i32; 3],
    /// The scrollbar's thumb is held, this far below its top.
    drag: Option<i32>,
    /// Muted player names, lower-case.
    muted: BTreeSet<String>,
    /// Who last sent the player a PM, for `/r`.
    reply_to: Option<String>,
    /// The name selected in the log, until the player edits the address.
    clicked_player: Option<String>,
    /// Who the player last messaged or replied to, for the PM tab.
    partner: Option<String>,
    /// Who the line being typed replies to, kept from when it began: a PM
    /// that arrives meanwhile is for the next reply.
    replying_to: Option<(ReplyBy, String)>,
    /// The input has focus: typing goes to the box and game hotkeys pause.
    focused: bool,
    /// The Chat button pinned the box open.
    pinned: bool,
    /// The game's cursor is over the shown box.
    hovered: bool,
    /// When the box last stopped being open.
    closed_at_ms: Option<u64>,
    draft: String,
    /// Where the box was last drawn, for clicks.
    layout: Option<ChatBoxLayout>,
    /// The names drawn in the log, for a click on a name.
    names: Vec<(BoxRect, String)>,
    /// The menu open on a player's name; it keeps the box open.
    menu: Option<NameMenu>,
    /// The other players' names, as `/w` takes them.
    players: Vec<String>,
    /// The local player's own name, which `/w` refuses.
    own_name: String,
    /// A network match: the box takes typing (otherwise it only shows lines).
    can_type: bool,
    /// An online match with the service's buddy list.
    online_buddies: bool,
}

/// What the menu on a player's name offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameAction {
    /// A PM to them, ready to type.
    Message,
    /// Mutes them, or lets them be heard again.
    Mute,
    /// Puts them on the online service's buddy list.
    AddFriend,
}

/// The menu a right click on a player's name opened, at that click.
#[derive(Debug, Clone, PartialEq)]
struct NameMenu {
    name: String,
    x: i32,
    y: i32,
    /// They may join the buddy list.
    can_add: bool,
    /// The entry the cursor is on.
    over: Option<NameAction>,
}

/// Where the open menu lands: the player's name over its entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameMenuLayout {
    pub frame: BoxRect,
    pub title: BoxRect,
    /// The entries on offer, top to bottom.
    pub entries: [Option<(NameAction, BoxRect)>; 3],
}

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl BoxRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// The text sizes the layout needs from the font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatBoxMetrics {
    pub line_height: i32,
    /// The Chat (or Messages) button's label width.
    pub button_text: i32,
    /// Each tab's label width, unread dot included.
    pub tab_text: [i32; 4],
    /// The widest text of the open menu.
    pub menu_text: i32,
}

/// The history's scrollbar: its track, and the thumb on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollBar {
    pub track: BoxRect,
    pub thumb: BoxRect,
    /// The most rows the history can be scrolled.
    pub most: usize,
}

/// Where the box's parts land on the screen this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChatBoxLayout {
    /// Everything the box covers now.
    pub frame: BoxRect,
    /// The open box's tabs, left to right in [`ChatTab::ALL`] order.
    pub tabs: Option<[BoxRect; 4]>,
    /// The lines: the open box's history panel, or the closed box's recent
    /// lines (no backing).
    pub log: BoxRect,
    /// The bottom row's Chat button and prompt (the input while typing).
    pub button: BoxRect,
    pub input: BoxRect,
    /// The open history's scrollbar, when it has more rows than fit.
    pub bar: Option<ScrollBar>,
    /// The menu open on a player's name, over the log.
    pub menu: Option<NameMenuLayout>,
    /// Rows the history is scrolled up, as drawn: never past its first line.
    pub scroll: usize,
    /// The box is open: hovered, pinned or typing.
    pub full: bool,
    pub line_height: i32,
    /// Rows the log has room for.
    pub lines: usize,
    /// How visible the box is, 0 (idle) to 1.
    pub alpha: f32,
}

impl ChatBoxLayout {
    /// The open history has `rows` rows and is scrolled up `scroll`, or as far
    /// as it goes: puts its scrollbar in place.
    pub fn set_history(&mut self, rows: usize, scroll: usize) {
        let most = rows.saturating_sub(self.lines);
        self.scroll = scroll.min(most);
        self.bar = (self.full && most > 0).then(|| {
            let log = self.log;
            let track = BoxRect::new(
                log.x + log.w - 1 - CHAT_BOX_BAR_W,
                log.y + 1,
                CHAT_BOX_BAR_W,
                log.h - 2,
            );
            let share = track.h as i64 * self.lines as i64 / rows as i64;
            let h = (share as i32).max(CHAT_BOX_THUMB_MIN_H).min(track.h);
            let above = i64::from(track.h - h) * (most - self.scroll) as i64 / most as i64;
            let thumb = BoxRect::new(track.x, track.y + above as i32, track.w, h);
            ScrollBar { track, thumb, most }
        });
    }

    /// Brings the closed box's log down to the `rows` its lines wrapped to.
    /// The log stands on the bottom row.
    pub fn fit_rows(&mut self, rows: usize) {
        let height = i32::try_from(rows).unwrap_or(0) * self.line_height;
        let spare = self.log.h - height;
        self.log.y += spare;
        self.log.h = height;
        self.frame.y += spare;
        self.frame.h -= spare;
        self.lines = rows;
    }
}

/// What a click on the box landed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatBoxHit {
    Tab(ChatTab),
    /// The history's scrollbar.
    Bar,
    /// An entry of the menu on a player's name.
    Menu(NameAction),
    /// The Chat button: pins the box open, or unpins it.
    Button,
    Input,
    /// A player's name in the log.
    Name(String),
    /// Elsewhere on the open box.
    Frame,
}

/// Space between the box and the battlefield's edges, and inside the box.
const CHAT_BOX_MARGIN: i32 = 8;
const CHAT_BOX_PAD: i32 = 4;
/// Space between the button and the prompt, and between tabs.
const CHAT_BOX_GAP: i32 = 4;

impl Default for ChatBox {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatBox {
    pub fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            arrived: VecDeque::new(),
            tab: ChatTab::All,
            text_tab: ChatTab::All,
            unread: [0; 4],
            scroll: 0,
            wheel: 0.0,
            fresh: 0,
            rows: VecDeque::new(),
            rows_key: [0; 3],
            drag: None,
            muted: BTreeSet::new(),
            reply_to: None,
            clicked_player: None,
            partner: None,
            replying_to: None,
            focused: false,
            pinned: false,
            hovered: false,
            closed_at_ms: None,
            draft: String::new(),
            layout: None,
            names: Vec::new(),
            menu: None,
            players: Vec::new(),
            own_name: String::new(),
            can_type: false,
            online_buddies: false,
        }
    }

    pub fn tab(&self) -> ChatTab {
        self.tab
    }

    pub fn unread(&self, tab: ChatTab) -> u32 {
        self.unread[tab.index()]
    }

    pub fn focused(&self) -> bool {
        self.focused
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    /// Whether the box is open (tabs and history): hovered, pinned, typing,
    /// with a player's menu open or its scrollbar held.
    pub fn full(&self, _now_ms: u64) -> bool {
        self.focused
            || self.pinned
            || self.hovered
            || self.menu.is_some()
            || self.drag.is_some()
    }

    /// What the match lets the box do: type (a network match) and add
    /// buddies (an online match).
    pub fn set_modes(&mut self, can_type: bool, online_buddies: bool) {
        self.can_type = can_type;
        self.online_buddies = can_type && online_buddies;
    }

    pub fn can_type(&self) -> bool {
        self.can_type
    }

    pub fn online_buddies(&self) -> bool {
        self.online_buddies
    }

    /// Opens the menu on `name` for a right click at (x, y), with Add friend
    /// if `can_add`; false for the local player, who has none.
    pub fn open_menu(&mut self, name: &str, x: i32, y: i32, can_add: bool) -> bool {
        if same_name(name, &self.own_name) {
            return false;
        }
        self.menu = Some(NameMenu {
            name: name.to_string(),
            x,
            y,
            can_add,
            over: None,
        });
        true
    }

    /// The player whose menu is open.
    pub fn menu_name(&self) -> Option<&str> {
        self.menu.as_ref().map(|menu| menu.name.as_str())
    }

    /// The entry of the open menu the cursor is on.
    pub fn menu_over(&self) -> Option<NameAction> {
        self.menu.as_ref().and_then(|menu| menu.over)
    }

    /// Closes the menu; whose it was, if one was open.
    pub fn close_menu(&mut self, now_ms: u64) -> Option<String> {
        let was = self.full(now_ms);
        let menu = self.menu.take()?;
        self.note_close(was, now_ms);
        Some(menu.name)
    }

    /// Where the open menu lands: its corner at the click, all of it on the
    /// log.
    fn menu_layout(&self, log: BoxRect, metrics: ChatBoxMetrics) -> Option<NameMenuLayout> {
        let menu = self.menu.as_ref()?;
        let row = metrics.line_height.max(1) + CHAT_BOX_PAD;
        let offered = [
            (NameAction::Message, self.can_type),
            (NameAction::Mute, true),
            (NameAction::AddFriend, menu.can_add),
        ];
        let count: i32 = offered.iter().map(|(_, on)| i32::from(*on)).sum();
        let w = (metrics.menu_text + 4 * CHAT_BOX_PAD).min(log.w);
        // A two-pixel frame, as the shell's drop-down lists have.
        let h = row * (1 + count) + 4;
        let x = menu.x.min(log.x + log.w - w).max(log.x);
        let y = menu.y.min(log.y + log.h - h).max(log.y);
        let nth = |n: i32| BoxRect::new(x + 2, y + 2 + row * n, w - 4, row);
        let mut n = 0;
        let entries = offered.map(|(action, on)| {
            on.then(|| {
                n += 1;
                (action, nth(n))
            })
        });
        Some(NameMenuLayout {
            frame: BoxRect::new(x, y, w, h),
            title: nth(0),
            entries,
        })
    }

    /// The game's cursor moved to (x, y): the box opens while it is over it,
    /// and a held scrollbar follows it.
    pub fn point_at(&mut self, x: i32, y: i32, now_ms: u64) {
        let hit = self.hit(x, y);
        self.set_hovered(hit.is_some(), now_ms);
        if let Some(menu) = &mut self.menu {
            menu.over = match hit {
                Some(ChatBoxHit::Menu(action)) => Some(action),
                _ => None,
            };
        }
        if let Some(held) = self.drag {
            self.drag_to(y - held);
        }
    }

    /// Scrolls to where the thumb's top is at height `top`.
    fn drag_to(&mut self, top: i32) {
        let Some(bar) = self.layout.and_then(|layout| layout.bar) else {
            return;
        };
        let room = i64::from(bar.track.h - bar.thumb.h);
        if room <= 0 {
            return;
        }
        let below = room - i64::from(top - bar.track.y).clamp(0, room);
        self.wheel = 0.0;
        self.scroll = ((below * bar.most as i64 + room / 2) / room) as usize;
        if self.scroll == 0 {
            self.fresh = 0;
        }
    }

    /// The game's cursor moved: whether it is over the shown box.
    pub fn set_hovered(&mut self, hovered: bool, now_ms: u64) {
        let was = self.full(now_ms);
        self.hovered = hovered;
        self.note_close(was, now_ms);
    }

    /// The Chat button: pins the box open, or lets it close.
    pub fn toggle_pinned(&mut self, now_ms: u64) {
        let was = self.full(now_ms);
        self.pinned = !self.pinned;
        self.note_close(was, now_ms);
    }

    fn note_close(&mut self, was_open: bool, now_ms: u64) {
        if was_open && !self.full(now_ms) {
            self.closed_at_ms = Some(now_ms);
            self.show_newest();
        }
    }

    /// When the closed box last had something to show: its newest line's
    /// fade, or its last close.
    fn shown_until(&self) -> Option<u64> {
        let faded = self.arrived.back().map(|at| at + CHAT_BOX_FADE_MS);
        faded.max(self.closed_at_ms)
    }

    /// How visible the box is at `now_ms`: 1 while open or with something
    /// to show, fading to 0 once idle.
    pub fn alpha(&self, now_ms: u64) -> f32 {
        if self.full(now_ms) {
            return 1.0;
        }
        let Some(until) = self.shown_until() else {
            return 0.0;
        };
        let idle_at = until + CHAT_BOX_IDLE_MS;
        if now_ms < idle_at {
            return 1.0;
        }
        let gone = now_ms - idle_at;
        if gone >= CHAT_BOX_FADE_IN_MS {
            0.0
        } else {
            1.0 - gone as f32 / CHAT_BOX_FADE_IN_MS as f32
        }
    }

    /// Whether the box is drawn and takes clicks.
    pub fn visible(&self, now_ms: u64) -> bool {
        self.alpha(now_ms) > 0.0
    }

    /// The box's place on the battlefield `tactical`: anchored to its
    /// bottom-left corner, growing up, and never past its edges. The closed
    /// box's log still has its full room ([`ChatBoxLayout::fit_rows`]).
    pub fn layout(&self, tactical: BoxRect, metrics: ChatBoxMetrics, now_ms: u64) -> ChatBoxLayout {
        let line_height = metrics.line_height.max(1);
        let full = self.full(now_ms);
        let bar = line_height + 2 * CHAT_BOX_PAD;
        let width = CHAT_BOX_WIDTH
            .min(tactical.w - 2 * CHAT_BOX_MARGIN)
            .max(bar * 6);
        let x = tactical.x + CHAT_BOX_MARGIN;
        let bottom = tactical.y + tactical.h - CHAT_BOX_MARGIN;
        let button_w = metrics.button_text + 4 * CHAT_BOX_PAD;
        let button = BoxRect::new(x, bottom - bar, button_w, bar);
        let input_x = button.x + button.w + CHAT_BOX_GAP;
        let input = BoxRect::new(input_x, bottom - bar, x + width - input_x, bar);
        let room = tactical.h - 2 * CHAT_BOX_MARGIN - bar - CHAT_BOX_GAP;
        // The open log's padding, under its tabs.
        let (tabs_h, pad) = if full {
            (bar, 2 * CHAT_BOX_PAD)
        } else {
            (0, 0)
        };
        let lines = usize::try_from((room - tabs_h - pad) / line_height)
            .unwrap_or(0)
            .clamp(1, CHAT_BOX_HISTORY_LINES);
        let log_h = i32::try_from(lines).unwrap_or(0) * line_height + pad;
        let log = BoxRect::new(x, button.y - CHAT_BOX_GAP - log_h, width, log_h);
        let tabs = full.then(|| {
            let y = log.y - bar;
            let mut left = x;
            metrics.tab_text.map(|text| {
                let rect = BoxRect::new(left, y, text + 4 * CHAT_BOX_PAD, bar);
                left += rect.w + 2;
                rect
            })
        });
        let top = tabs.map_or(log.y, |tabs| tabs[0].y);
        let frame = BoxRect::new(x, top, width, bottom - top);
        ChatBoxLayout {
            frame,
            tabs,
            log,
            button,
            input,
            bar: None,
            menu: self.menu_layout(log, metrics),
            scroll: self.scroll,
            full,
            line_height,
            lines,
            alpha: self.alpha(now_ms),
        }
    }

    /// The other players at match start, for both the label and the address.
    /// The live recipient list is checked separately at submission.
    pub fn set_players(&mut self, players: Vec<String>) {
        self.players = players;
    }

    /// The local player's own name: a PM to it is refused, not sent.
    pub fn set_own_name(&mut self, name: &str) {
        self.own_name = name.to_string();
    }

    /// Where the line being typed goes now, or before typing, where Enter
    /// would start one.
    pub fn label(&self) -> ChatDestination {
        let tab = if self.focused {
            self.tab
        } else {
            self.text_tab
        };
        self.destination_on(tab, &[])
    }

    /// Keeps where the box was drawn, and its names, for clicks.
    pub fn set_drawn(&mut self, layout: ChatBoxLayout, names: Vec<(BoxRect, String)>) {
        if layout.full {
            self.scroll = layout.scroll;
            self.fresh = 0;
        }
        self.layout = Some(layout);
        self.names = names;
    }

    /// Hides the box until it is drawn again.
    pub fn clear_drawn(&mut self) {
        self.layout = None;
        self.names.clear();
        self.menu = None;
        self.drag = None;
    }

    /// What a click at (x, y) lands on. The closed box takes clicks only on
    /// its bottom row, the idle box none; the rest passes through to the
    /// battlefield.
    pub fn hit(&self, x: i32, y: i32) -> Option<ChatBoxHit> {
        let layout = self.layout.as_ref()?;
        if layout.alpha <= 0.0 {
            return None;
        }
        if let Some(menu) = layout.menu
            && self.menu.is_some()
            && menu.frame.contains(x, y)
        {
            let entry = menu.entries.iter().flatten();
            let mut under = entry.filter(|(_, rect)| rect.contains(x, y));
            return Some(
                under
                    .next()
                    .map_or(ChatBoxHit::Frame, |(action, _)| ChatBoxHit::Menu(*action)),
            );
        }
        if layout.button.contains(x, y) {
            return Some(ChatBoxHit::Button);
        }
        if layout.input.contains(x, y) {
            return Some(ChatBoxHit::Input);
        }
        if !layout.full || !layout.frame.contains(x, y) {
            return None;
        }
        if let Some(tabs) = layout.tabs
            && let Some(n) = tabs.iter().position(|tab| tab.contains(x, y))
        {
            return Some(ChatBoxHit::Tab(ChatTab::ALL[n]));
        }
        if layout.bar.is_some_and(|bar| bar.track.contains(x, y)) {
            return Some(ChatBoxHit::Bar);
        }
        if let Some((_, name)) = self.names.iter().find(|(rect, _)| rect.contains(x, y)) {
            return Some(ChatBoxHit::Name(name.clone()));
        }
        Some(ChatBoxHit::Frame)
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// Whether the draft is one of the box's own commands (`/w`, `/r`,
    /// `/mute` and their other words), which never go out as chat.
    pub fn draft_is_command(&self) -> bool {
        command(&self.draft).is_some()
    }

    pub fn set_draft(&mut self, draft: impl Into<String>) {
        self.draft = draft.into();
        if let Some(name) = &self.clicked_player
            && self.draft.strip_prefix("/w ").and_then(|rest| rest.strip_prefix(name.as_str()))
                .is_none_or(|tail| !tail.is_empty() && !tail.starts_with(' '))
        {
            self.clicked_player = None;
        }
        self.hold_player();
    }

    /// A whole line from a phone's own keyboard. It follows what the open
    /// input holds, such as the `/w` a click on a name starts, unless it is
    /// such a command itself.
    pub fn type_line(&mut self, line: &str) {
        if !self.focused {
            self.open(None);
            // Text kept here is out of sight, but the prompt still says who
            // a command is for.
            if command(&self.draft).is_none() {
                self.draft.clear();
            }
        }
        if command(line).is_some() {
            // An explicit phone command replaces even a clicked address
            // that is a prefix of the new one. A bare name awaits its text.
            self.clicked_player = None;
            self.set_draft(format!("{line} "));
        } else {
            self.set_draft(format!("{} {line}", self.draft.trim_end()));
        }
    }

    /// How the input's line picks its player, if it is a reply. On the PM tab
    /// that is from the moment the input opens.
    fn reply_by(&self) -> Option<ReplyBy> {
        match command(&self.draft) {
            Some(Command::Reply(_)) => Some(ReplyBy::Command),
            Some(Command::Whisper(_) | Command::Mute { .. }) => None,
            None => (self.tab == ChatTab::Pm && (self.focused || !self.draft.is_empty()))
                .then_some(ReplyBy::PmTab),
        }
    }

    /// Who a reply picked `by` goes to: the player it began with, or the one
    /// it would begin with now.
    fn reply_player(&self, by: ReplyBy) -> Option<&String> {
        match (&self.replying_to, by) {
            (Some((held, name)), _) if *held == by => Some(name),
            (_, ReplyBy::Command) => self.reply_to.as_ref(),
            (_, ReplyBy::PmTab) => self.partner.as_ref().or(self.reply_to.as_ref()),
        }
    }

    /// Keeps the player the input's reply began with, or lets go of them once
    /// the line is no reply.
    fn hold_player(&mut self) {
        if self.draft.is_empty() {
            self.clicked_player = None;
        }
        self.replying_to = self
            .reply_by()
            .and_then(|by| Some((by, self.reply_player(by)?.clone())));
    }

    pub fn is_muted(&self, name: &str) -> bool {
        self.muted.contains(&name.to_lowercase())
    }

    pub fn set_muted(&mut self, name: &str, muted: bool) {
        let key = name.to_lowercase();
        if muted {
            self.muted.insert(key);
        } else {
            self.muted.remove(&key);
        }
    }

    /// Mutes `name`, or lets them be heard again; whether they are muted now.
    /// None for the local player, who cannot be.
    pub fn toggle_mute(&mut self, name: &str) -> Option<bool> {
        if same_name(name, &self.own_name) {
            return None;
        }
        let muted = !self.is_muted(name);
        self.set_muted(name, muted);
        Some(muted)
    }

    /// Rows the open box's history is scrolled up from its newest. It may be
    /// more than there are until the box is drawn.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// How many of the newest lines came since the scrolled history was
    /// drawn, whose rows add to [`Self::scroll`].
    pub fn fresh(&self) -> usize {
        self.fresh
    }

    /// The mouse wheel over the open box, in notches, away from the player
    /// (older lines) positive. A trackpad's small steps add up.
    pub fn turn_wheel(&mut self, notches: f32) {
        if !notches.is_finite() {
            return;
        }
        self.menu = None;
        self.wheel += notches * CHAT_BOX_WHEEL_ROWS;
        let rows = self.wheel.trunc();
        self.wheel -= rows;
        self.scroll_by(rows as isize);
    }

    /// Scrolls the history `rows` rows, to older ones when positive.
    fn scroll_by(&mut self, rows: isize) {
        self.scroll = self.scroll.saturating_add_signed(rows);
        if self.scroll == 0 {
            self.fresh = 0;
        }
    }

    /// Page Up or Page Down: a boxful of rows, less one to read on from.
    pub fn page(&mut self, older: bool) {
        self.menu = None;
        let rows = self.layout.map_or(1, |layout| layout.lines);
        let rows = isize::try_from(rows.saturating_sub(1).max(1)).unwrap_or(1);
        self.scroll_by(if older { rows } else { -rows });
    }

    /// Back to the newest lines.
    fn show_newest(&mut self) {
        self.menu = None;
        self.scroll = 0;
        self.wheel = 0.0;
        self.fresh = 0;
    }

    /// A left press on the scrollbar at height `y`: it takes hold of the
    /// thumb, or beside it pages that way.
    pub fn press_bar(&mut self, y: i32) {
        self.menu = None;
        let Some(ScrollBar { thumb, .. }) = self.layout.and_then(|layout| layout.bar) else {
            return;
        };
        if y < thumb.y {
            self.page(true);
        } else if y >= thumb.y + thumb.h {
            self.page(false);
        } else {
            self.drag = Some(y - thumb.y);
        }
    }

    /// The left button came up; whether it let go of the scrollbar's thumb.
    pub fn release_bar(&mut self, now_ms: u64) -> bool {
        let was = self.full(now_ms);
        let held = self.drag.take().is_some();
        self.note_close(was, now_ms);
        held
    }

    /// Whether the scrollbar's thumb is held.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The lines on `tab`, oldest first, each with its place in the box and
    /// the rows it was last drawn to wrap to under `key` (0: not known).
    pub fn counted_lines(&self, tab: ChatTab, key: [i32; 3]) -> Vec<(usize, &ChatLine, usize)> {
        let known = key == self.rows_key;
        self.lines
            .iter()
            .zip(&self.rows)
            .enumerate()
            .filter(|(_, (line, _))| line.kind.shows_on(tab))
            .map(|(at, (line, rows))| (at, line, if known { usize::from(*rows) } else { 0 }))
            .collect()
    }

    /// Keeps the rows that lines, by their place in the box, wrap to under
    /// `key`, before another line arrives.
    pub fn set_rows(&mut self, key: [i32; 3], counted: &[(usize, usize)]) {
        if key != self.rows_key {
            self.rows_key = key;
            self.rows.iter_mut().for_each(|rows| *rows = 0);
        }
        for (at, count) in counted {
            if let Some(rows) = self.rows.get_mut(*at) {
                *rows = u16::try_from(*count).unwrap_or(u16::MAX);
            }
        }
    }

    /// Adds a line that arrived at `now_ms`, unless its sender is muted
    /// (system lines always show). Tabs other than the one in view that show
    /// it are marked unread.
    pub fn push(&mut self, line: ChatLine, now_ms: u64) -> bool {
        if line.kind != ChatLineKind::System
            && line
                .sender
                .as_deref()
                .is_some_and(|name| self.is_muted(name))
        {
            return false;
        }
        if line.kind == ChatLineKind::PmFrom {
            self.reply_to.clone_from(&line.sender);
        }
        if let ChatLineKind::PmTo { to } = &line.kind {
            self.partner = Some(to.clone());
        }
        self.hold_player();
        for tab in ChatTab::ALL {
            if tab != self.tab && line.kind.shows_on(tab) {
                self.unread[tab.index()] = self.unread[tab.index()].saturating_add(1);
            }
        }
        if self.scroll > 0 && line.kind.shows_on(self.tab) {
            self.fresh += 1;
        }
        if self.lines.len() == CHAT_BOX_SCROLLBACK {
            self.lines.pop_front();
            self.arrived.pop_front();
            self.rows.pop_front();
        }
        self.lines.push_back(line);
        self.arrived.push_back(now_ms);
        self.rows.push_back(0);
        true
    }

    /// The tab's last `count` lines, oldest first.
    pub fn lines(&self, tab: ChatTab, count: usize) -> Vec<&ChatLine> {
        let mut out: Vec<&ChatLine> = self
            .lines
            .iter()
            .rev()
            .filter(|line| line.kind.shows_on(tab))
            .take(count)
            .collect();
        out.reverse();
        out
    }

    /// The closed box's lines: up to `count` of any kind that arrived in the
    /// last [`CHAT_BOX_FADE_MS`], oldest first.
    pub fn recent_lines(&self, now_ms: u64, count: usize) -> Vec<&ChatLine> {
        let mut out: Vec<&ChatLine> = self
            .lines
            .iter()
            .zip(&self.arrived)
            .rev()
            .take_while(|(_, at)| now_ms < **at + CHAT_BOX_FADE_MS)
            .map(|(line, _)| line)
            .take(count)
            .collect();
        out.reverse();
        out
    }

    /// Shows `tab`, another one from its newest line, and clears its unread
    /// mark.
    pub fn select_tab(&mut self, tab: ChatTab) {
        if tab != self.tab {
            self.show_newest();
        }
        self.menu = None;
        self.tab = tab;
        if tab.writable() {
            self.text_tab = tab;
        }
        self.unread[tab.index()] = 0;
        self.hold_player();
    }

    /// A chat key or a click on the prompt: the open box, typing, on `tab`,
    /// or on the last tab used that takes text when None.
    pub fn open(&mut self, tab: Option<ChatTab>) {
        self.focused = true;
        self.select_tab(tab.unwrap_or(self.text_tab));
    }

    /// A click on a player's name: a PM to them, ready to type.
    pub fn click_name(&mut self, name: &str) {
        self.open(None);
        self.set_draft(format!("/w {name} "));
        self.clicked_player = Some(name.to_owned());
    }

    /// Escape: the input loses focus and the draft goes.
    pub fn cancel(&mut self, now_ms: u64) {
        self.draft.clear();
        self.unfocus(now_ms);
    }

    /// The input closed without Enter or Escape (another line took the
    /// keys, the view changed): the draft stays for the next open.
    pub fn lose_focus(&mut self, now_ms: u64) {
        if self.focused {
            self.unfocus(now_ms);
        }
    }

    fn unfocus(&mut self, now_ms: u64) {
        let was = self.full(now_ms);
        self.focused = false;
        self.note_close(was, now_ms);
        self.hold_player();
    }

    /// The label in front of the input for the current draft and tab, which
    /// follows a `/w Name ` or `/r ` as it is typed.
    pub fn destination(&self, players: &[&str]) -> ChatDestination {
        self.destination_on(self.tab, players)
    }

    // A click names one player even when the message starts with part
    // of another player's name. Submission still checks they are present.
    fn whisper<'a, 'p>(&'p self, rest: &'a str, players: &[&'p str]) -> Option<(&'p str, &'a str)> {
        if let Some(name) = self.clicked_player.as_deref() {
            return match_player(rest, [name]);
        }
        // The longest name that matched the displayed draft must keep
        // owning the address even if a shorter name is still connected.
        let own = self.own_name.as_str();
        if self.players.is_empty() {
            match_player(rest, players.iter().copied().chain([own]))
        } else {
            match_player(rest, self.players.iter().map(String::as_str).chain([own]))
        }
    }

    fn destination_on(&self, tab: ChatTab, players: &[&str]) -> ChatDestination {
        match command(&self.draft) {
            Some(Command::Whisper(rest)) => {
                if let Some((name, _)) = self.whisper(rest, players)
                    && !same_name(name, &self.own_name)
                {
                    return ChatDestination::Player(name.to_string());
                }
            }
            Some(Command::Reply(_)) => {
                if let Some(name) = self.reply_player(ReplyBy::Command) {
                    return ChatDestination::Player(name.clone());
                }
            }
            Some(Command::Mute { on, .. }) => {
                return ChatDestination::Mute {
                    name: String::new(),
                    on,
                };
            }
            None => {}
        }
        self.tab_destination(tab)
    }

    /// Where `tab` sends plain text.
    fn tab_destination(&self, tab: ChatTab) -> ChatDestination {
        match tab {
            ChatTab::All => ChatDestination::All,
            ChatTab::Allied => ChatDestination::Allied,
            ChatTab::System => ChatDestination::ReadOnly,
            ChatTab::Pm => match self.reply_player(ReplyBy::PmTab) {
                Some(name) => ChatDestination::Player(name.clone()),
                None => ChatDestination::NoPartner,
            },
        }
    }

    /// Enter: where the draft goes and its text; a mute command is carried
    /// out here and has none. On success the draft clears
    /// and the input loses focus; on an error the draft stays, focused.
    /// `players` are the other players still connected to the match.
    pub fn submit(&mut self, players: &[&str], now_ms: u64) -> Result<ChatSend, ChatBoxError> {
        let send = self.parse(players)?;
        match &send.to {
            ChatDestination::Player(name) => self.partner = Some(name.clone()),
            ChatDestination::Mute { name, on } => self.set_muted(name, *on),
            _ => {}
        }
        self.show_newest();
        self.draft.clear();
        self.unfocus(now_ms);
        Ok(send)
    }

    /// Whom `/mute name` or `/unmute name` is about; a muted player may have
    /// left the match.
    fn mute_name(&self, name: &str, on: bool, players: &[&str]) -> Result<String, ChatBoxError> {
        if name.is_empty() {
            return Err(ChatBoxError::MuteNoName);
        }
        if same_name(name, &self.own_name) {
            return Err(ChatBoxError::MuteYourself);
        }
        let known = players.iter().find(|player| same_name(name, player));
        let named = known.map_or(name, |player| *player).to_string();
        if on {
            if known.is_none() {
                return Err(ChatBoxError::UnknownPlayer(named));
            }
        } else if !self.is_muted(name) {
            return Err(ChatBoxError::NotMuted(named));
        }
        Ok(named)
    }

    fn parse(&self, players: &[&str]) -> Result<ChatSend, ChatBoxError> {
        let (to, text) = match command(&self.draft) {
            Some(Command::Whisper(rest)) => {
                if rest.trim().is_empty() {
                    return Err(ChatBoxError::MissingPlayer);
                }
                let (name, text) = self.whisper(rest, players).ok_or_else(|| {
                    let word = rest.split_whitespace().next().unwrap_or_default();
                    ChatBoxError::UnknownPlayer(word.to_string())
                })?;
                if same_name(name, &self.own_name) {
                    return Err(ChatBoxError::Yourself);
                }
                (ChatDestination::Player(name.to_string()), text)
            }
            Some(Command::Reply(text)) => {
                let name = self
                    .reply_player(ReplyBy::Command)
                    .ok_or(ChatBoxError::NoReplyTarget)?;
                (ChatDestination::Player(name.clone()), text)
            }
            Some(Command::Mute { rest, on }) => {
                let name = self.mute_name(rest.trim(), on, players)?;
                return Ok(ChatSend {
                    to: ChatDestination::Mute { name, on },
                    text: String::new(),
                });
            }
            None => match self.destination(players) {
                ChatDestination::ReadOnly => return Err(ChatBoxError::ReadOnly),
                ChatDestination::NoPartner => return Err(ChatBoxError::NoPmPartner),
                to => (to, self.draft.as_str()),
            },
        };
        let text = text.trim();
        if text.is_empty() {
            return Err(ChatBoxError::Empty);
        }
        if let ChatDestination::Player(name) = &to {
            // A duplicate in the launch roster stays ambiguous even when
            // only one of its sources is still connected.
            if self
                .players
                .iter()
                .filter(|p| p.eq_ignore_ascii_case(name))
                .nth(1)
                .is_some()
            {
                return Err(ChatBoxError::AmbiguousPlayer(name.clone()));
            }
            if !players.contains(&name.as_str()) {
                return Err(ChatBoxError::UnknownPlayer(name.clone()));
            }
        }
        Ok(ChatSend {
            to,
            text: text.to_string(),
        })
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn line(kind: ChatLineKind, sender: Option<&str>, text: &str) -> ChatLine {
        ChatLine {
            kind,
            sender: sender.map(str::to_string),
            text: text.to_string(),
            rgb: [1.0; 3],
            clock_min: 0,
        }
    }

    const PLAYERS: [&str; 3] = ["Bob", "Bobby Tables", "Ann"];
    const METRICS: ChatBoxMetrics = ChatBoxMetrics {
        line_height: 19,
        button_text: 30,
        tab_text: [20, 40, 20, 50],
        menu_text: 100,
    };

    #[test]
    fn the_tabs_are_all_allies_pm_system() {
        assert_eq!(
            ChatTab::ALL,
            [ChatTab::All, ChatTab::Allied, ChatTab::Pm, ChatTab::System]
        );
        for (n, tab) in ChatTab::ALL.into_iter().enumerate() {
            assert_eq!(tab.index(), n);
        }
    }

    #[test]
    fn each_kind_shows_on_its_tabs() {
        let pm = ChatLineKind::PmFrom;
        assert!(pm.shows_on(ChatTab::All) && pm.shows_on(ChatTab::Pm));
        assert!(!pm.shows_on(ChatTab::Allied) && !pm.shows_on(ChatTab::System));
        let allied = ChatLineKind::Allied;
        assert!(allied.shows_on(ChatTab::All) && allied.shows_on(ChatTab::Allied));
        assert!(!ChatLineKind::Public.shows_on(ChatTab::Allied));
        let system = ChatLineKind::System;
        assert!(system.shows_on(ChatTab::System));
        assert!(ChatTab::ALL[..3].iter().all(|&tab| !system.shows_on(tab)));
    }

    #[test]
    fn the_stamp_is_the_local_clock_time() {
        let mut l = line(ChatLineKind::Public, Some("Bob"), "hi");
        l.clock_min = 9 * 60 + 5;
        assert_eq!(l.stamp(), "09:05");
        l.clock_min = 23 * 60 + 59;
        assert_eq!(l.stamp(), "23:59");
    }

    #[test]
    fn tabs_out_of_view_are_marked_unread_until_opened() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::Allied, Some("Ann"), "go"), 0);
        chat.push(line(ChatLineKind::System, None, "Bob left"), 0);
        assert_eq!(chat.unread(ChatTab::All), 0);
        assert_eq!(chat.unread(ChatTab::Allied), 1);
        assert_eq!(chat.unread(ChatTab::System), 1);
        chat.select_tab(ChatTab::Allied);
        assert_eq!(chat.unread(ChatTab::Allied), 0);
        chat.push(line(ChatLineKind::Public, Some("Bob"), "gg"), 0);
        assert_eq!(chat.unread(ChatTab::All), 1);
    }

    #[test]
    fn a_muted_player_is_hidden_but_system_lines_stay() {
        let mut chat = ChatBox::new();
        chat.set_muted("BOB", true);
        assert!(!chat.push(line(ChatLineKind::Public, Some("Bob"), "spam"), 0));
        assert!(!chat.push(line(ChatLineKind::PmFrom, Some("bob"), "spam"), 0));
        assert!(chat.push(line(ChatLineKind::System, Some("Bob"), "Bob left"), 0));
        assert!(chat.lines(ChatTab::All, 10).is_empty());
        chat.set_muted("Bob", false);
        assert!(chat.push(line(ChatLineKind::Public, Some("Bob"), "sorry"), 0));
    }

    #[test]
    fn lines_are_the_tabs_newest_oldest_first_and_scrollback_is_bounded() {
        let mut chat = ChatBox::new();
        for n in 0..CHAT_BOX_SCROLLBACK + 3 {
            chat.push(line(ChatLineKind::Public, Some("Ann"), &n.to_string()), 0);
        }
        let last: Vec<_> = chat
            .lines(ChatTab::All, 2)
            .iter()
            .map(|l| l.text.clone())
            .collect();
        let n = CHAT_BOX_SCROLLBACK + 3;
        assert_eq!(last, [(n - 2).to_string(), (n - 1).to_string()]);
        assert_eq!(
            chat.lines(ChatTab::All, usize::MAX).len(),
            CHAT_BOX_SCROLLBACK
        );
    }

    #[test]
    fn the_closed_box_shows_recent_lines_then_goes_idle() {
        let mut chat = ChatBox::new();
        assert!(!chat.visible(0));
        chat.push(line(ChatLineKind::Public, Some("Ann"), "old"), 0);
        chat.push(line(ChatLineKind::System, None, "Bob left"), 5_000);
        assert_eq!(chat.recent_lines(10_000, 5).len(), 2);
        let texts: Vec<_> = chat
            .recent_lines(CHAT_BOX_FADE_MS + 1_000, 5)
            .iter()
            .map(|l| l.text.clone())
            .collect();
        assert_eq!(texts, ["Bob left"]);
        let faded = 5_000 + CHAT_BOX_FADE_MS;
        assert!(chat.recent_lines(faded, 5).is_empty());
        assert_eq!(chat.alpha(faded + CHAT_BOX_IDLE_MS - 1), 1.0);
        let half = chat.alpha(faded + CHAT_BOX_IDLE_MS + CHAT_BOX_FADE_IN_MS / 2);
        assert!(half > 0.0 && half < 1.0);
        assert!(!chat.visible(faded + CHAT_BOX_IDLE_MS + CHAT_BOX_FADE_IN_MS));
    }

    #[test]
    fn hover_pin_and_typing_open_the_box_and_closing_restarts_the_idle_wait() {
        let mut chat = ChatBox::new();
        chat.set_hovered(true, 0);
        assert!(chat.full(0) && chat.visible(0));
        chat.set_hovered(false, 100);
        assert!(!chat.full(100));
        assert!(chat.visible(100 + CHAT_BOX_IDLE_MS - 1));
        assert!(!chat.visible(100 + CHAT_BOX_IDLE_MS + CHAT_BOX_FADE_IN_MS));
        chat.toggle_pinned(200);
        assert!(chat.full(50_000));
        chat.toggle_pinned(50_000);
        assert!(!chat.full(50_000));
        chat.open(Some(ChatTab::Allied));
        assert!(chat.full(60_000) && chat.focused());
        chat.cancel(60_000);
        assert!(!chat.full(60_000) && chat.visible(60_000));
        chat.open(None);
        assert_eq!(chat.tab(), ChatTab::Allied);
    }

    #[test]
    fn the_label_follows_the_tab_and_a_typed_command() {
        let mut chat = ChatBox::new();
        assert_eq!(chat.destination(&PLAYERS), ChatDestination::All);
        chat.select_tab(ChatTab::Allied);
        assert_eq!(chat.destination(&PLAYERS), ChatDestination::Allied);
        chat.select_tab(ChatTab::System);
        assert_eq!(chat.destination(&PLAYERS), ChatDestination::ReadOnly);
        chat.select_tab(ChatTab::Pm);
        assert_eq!(chat.destination(&PLAYERS), ChatDestination::NoPartner);
        chat.select_tab(ChatTab::All);
        chat.set_draft("/w ann");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
        chat.set_draft("/pm Bobby Tables hello");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Bobby Tables".into())
        );
        chat.set_draft("/w Bo");
        assert_eq!(chat.destination(&PLAYERS), ChatDestination::All);
    }

    #[test]
    fn a_pm_only_goes_to_a_player_in_the_match_online_too() {
        let mut chat = ChatBox::new();
        chat.set_modes(true, true);
        chat.open(None);
        for draft in ["/w Zed hello", "/page Zed hello", "/mute Zed"] {
            chat.set_draft(draft);
            assert_ne!(
                chat.destination(&PLAYERS),
                ChatDestination::Player("Zed".into())
            );
            assert_eq!(
                chat.submit(&PLAYERS, 0),
                Err(ChatBoxError::UnknownPlayer("Zed".into())),
                "{draft}"
            );
            assert_eq!(chat.draft(), draft, "it stays");
        }
        // A reply to someone who has left goes nowhere either.
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "psst"), 0);
        chat.set_draft("/r hi");
        assert_eq!(
            chat.submit(&["Bob"], 0),
            Err(ChatBoxError::UnknownPlayer("Ann".into()))
        );
        assert_eq!(chat.draft(), "/r hi");
        // Only a network match has buddies to add to.
        assert!(chat.online_buddies());
        chat.set_modes(false, true);
        assert!(!chat.online_buddies());
    }

    #[test]
    fn whisper_sends_privately_and_becomes_the_pm_partner() {
        let mut chat = ChatBox::new();
        chat.open(None);
        chat.set_draft("/w bob  see you ");
        let send = chat.submit(&PLAYERS, 100).unwrap();
        assert_eq!(
            send,
            ChatSend {
                to: ChatDestination::Player("Bob".into()),
                text: "see you".into()
            }
        );
        assert_eq!(chat.draft(), "");
        assert!(!chat.focused());
        chat.select_tab(ChatTab::Pm);
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Bob".into())
        );
    }

    #[test]
    fn a_received_pm_makes_the_pm_tab_reply_to_its_sender() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "psst"), 0);
        chat.select_tab(ChatTab::Pm);
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
    }

    #[test]
    fn a_pm_to_yourself_is_refused_even_online() {
        let mut chat = ChatBox::new();
        chat.set_modes(true, true);
        chat.set_own_name("Ann");
        chat.open(Some(ChatTab::All));
        chat.set_draft("/w ann hi");
        assert_eq!(chat.label(), ChatDestination::All);
        assert_eq!(chat.submit(&["Bob"], 0), Err(ChatBoxError::Yourself));
        assert_eq!(chat.draft(), "/w ann hi");
    }

    #[test]
    fn reply_goes_to_the_last_pm_sender() {
        let mut chat = ChatBox::new();
        chat.open(None);
        chat.set_draft("/r hi");
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::NoReplyTarget));
        assert_eq!(chat.draft(), "/r hi");
        assert!(chat.focused());
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "psst"), 0);
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
        let send = chat.submit(&PLAYERS, 0).unwrap();
        assert_eq!(send.to, ChatDestination::Player("Ann".into()));
        assert_eq!(send.text, "hi");
    }

    #[test]
    fn every_usual_word_for_a_pm_or_a_reply_is_private() {
        let mut chat = ChatBox::new();
        for word in [
            "/w", "/pm", "/page", "/whisper", "/msg", "/tell", "/Tell", " /w",
        ] {
            chat.set_draft(format!("{word} Bob hi"));
            assert_eq!(
                chat.submit(&PLAYERS, 0).unwrap().to,
                ChatDestination::Player("Bob".into()),
                "{word}"
            );
        }
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "psst"), 0);
        for word in ["/r", "/reply", "/Reply"] {
            chat.set_draft(format!("{word} hi"));
            assert_eq!(
                chat.submit(&PLAYERS, 0).unwrap().to,
                ChatDestination::Player("Ann".into()),
                "{word}"
            );
        }
    }

    #[test]
    fn a_full_width_space_ends_a_commands_word() {
        let mut chat = ChatBox::new();
        chat.set_draft("/w\u{3000}Bob hi");
        assert!(chat.draft_is_command());
        assert_eq!(
            chat.submit(&PLAYERS, 0).unwrap().to,
            ChatDestination::Player("Bob".into())
        );
        chat.set_draft("/wave hi");
        assert!(!chat.draft_is_command());
    }

    #[test]
    fn a_delayed_translation_does_not_redirect_a_reply() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "one"), 1);
        chat.push(line(ChatLineKind::PmFrom, Some("Bob"), "two"), 2);
        chat.push(line(ChatLineKind::PmTranslation, Some("Ann"), "first"), 3);
        assert_eq!(chat.lines(ChatTab::Pm, 1)[0].text, "first");
        chat.open(None);
        chat.set_draft("/r yes");
        assert_eq!(
            chat.submit(&PLAYERS, 4).unwrap().to,
            ChatDestination::Player("Bob".into())
        );
    }

    #[test]
    fn a_name_shared_with_the_sender_is_resolved_before_refusing_self_chat() {
        let mut chat = ChatBox::new();
        chat.set_own_name("Ann");
        chat.click_name("Ann Lee");
        chat.type_line("hello");
        let to = ChatDestination::Player("Ann Lee".into());
        assert_eq!(chat.destination(&["Ann Lee"]), to);
        assert_eq!(chat.submit(&["Ann Lee"], 1).unwrap().to, to);
        chat.set_draft("/w Ann Lee hello");
        assert_eq!(chat.submit(&["Ann Lee"], 2).unwrap().to, to);
        chat.set_own_name("Ann Lee");
        chat.click_name("Ann");
        chat.type_line("Lee is coming");
        let sent = chat.submit(&["Ann"], 3).unwrap();
        assert_eq!(sent.to, ChatDestination::Player("Ann".into()));
        assert_eq!(sent.text, "Lee is coming");
    }

    #[test]
    fn a_duplicate_address_stays_ambiguous_after_one_source_leaves() {
        let mut chat = ChatBox::new();
        chat.set_players(vec!["Ann".into(), "ANN".into()]);
        chat.open(None);
        chat.set_draft("/w Ann hello");
        assert_eq!(
            chat.submit(&["Ann"], 1),
            Err(ChatBoxError::AmbiguousPlayer("Ann".into()))
        );
        assert_eq!(chat.draft(), "/w Ann hello");
        assert!(chat.focused());
    }

    #[test]
    fn a_clicked_player_stays_the_recipient_when_names_overlap() {
        let mut chat = ChatBox::new();
        let names = ["Ann", "Ann Lee"];
        chat.click_name("Ann");
        chat.type_line("Lee is coming");
        assert_eq!(chat.destination(&names), ChatDestination::Player("Ann".into()));
        let sent = chat.submit(&names, 1).unwrap();
        assert_eq!(sent.to, ChatDestination::Player("Ann".into()));
        assert_eq!(sent.text, "Lee is coming");
        chat.click_name("Ann Lee");
        chat.set_draft("/w Ann Lee hello");
        assert_eq!(
            chat.submit(&["Ann"], 2),
            Err(ChatBoxError::UnknownPlayer("Ann Lee".into()))
        );
        chat.set_draft("/w Ann hello");
        assert_eq!(chat.submit(&names, 3).unwrap().to, ChatDestination::Player("Ann".into()));
    }

    #[test]
    fn a_reply_keeps_its_player_while_it_is_typed() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::PmFrom, Some("Bob"), "psst"), 0);
        chat.open(None);
        chat.set_draft("/r on my");
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "hey"), 0);
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Bob".into())
        );
        chat.set_draft("/r on my way");
        assert_eq!(
            chat.submit(&PLAYERS, 0).unwrap().to,
            ChatDestination::Player("Bob".into())
        );
        chat.open(None);
        chat.set_draft("/r hi");
        assert_eq!(
            chat.submit(&PLAYERS, 0).unwrap().to,
            ChatDestination::Player("Ann".into()),
            "the next reply is to the newest PM"
        );
    }

    #[test]
    fn a_dropped_reply_lets_go_of_its_player() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::PmFrom, Some("Bob"), "psst"), 0);
        chat.open(None);
        chat.set_draft("/r");
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "hey"), 0);
        chat.set_draft("/");
        chat.set_draft("/r");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
        chat.push(line(ChatLineKind::PmFrom, Some("Bob"), "well?"), 0);
        chat.cancel(0);
        chat.open(None);
        chat.set_draft("/r");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Bob".into())
        );
    }

    #[test]
    fn the_pm_tab_keeps_the_player_its_input_opened_on() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::PmFrom, Some("Bob"), "psst"), 0);
        chat.open(Some(ChatTab::Pm));
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "hey"), 0);
        chat.set_draft("hello");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Bob".into())
        );
        chat.set_draft("/r hello");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into()),
            "/r answers the newest PM on any tab"
        );
        chat.cancel(0);
        chat.open(None);
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
    }

    #[test]
    fn enter_leaves_the_system_tab_for_the_last_one_that_takes_text() {
        let mut chat = ChatBox::new();
        chat.select_tab(ChatTab::Allied);
        chat.select_tab(ChatTab::System);
        assert_eq!(
            chat.label(),
            ChatDestination::Allied,
            "the prompt says where Enter goes"
        );
        chat.open(None);
        assert_eq!(chat.tab(), ChatTab::Allied);
        chat.set_draft("go");
        chat.select_tab(ChatTab::System);
        assert_eq!(
            chat.label(),
            ChatDestination::ReadOnly,
            "picked while typing"
        );
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::ReadOnly));
    }

    #[test]
    fn a_phones_line_follows_the_open_input_unless_it_is_a_command() {
        let mut chat = ChatBox::new();
        chat.set_players(PLAYERS.map(String::from).to_vec());
        let send = |chat: &mut ChatBox, line: &str| {
            chat.type_line(line);
            chat.submit(&PLAYERS, 0)
        };
        let bob = |text: &str| ChatSend {
            to: ChatDestination::Player("Bob".into()),
            text: text.into(),
        };
        let all = |text: &str| ChatSend {
            to: ChatDestination::All,
            text: text.into(),
        };
        chat.click_name("Bob");
        assert_eq!(send(&mut chat, "hi"), Ok(bob("hi")));
        assert_eq!(send(&mut chat, "/w Bob"), Err(ChatBoxError::Empty));
        assert_eq!(send(&mut chat, "hi"), Ok(bob("hi")), "the PM it began");
        chat.open(None);
        chat.set_draft("attack at");
        assert_eq!(send(&mut chat, "noon"), Ok(all("attack at noon")));
        chat.open(None);
        chat.set_draft("attack at ");
        assert_eq!(send(&mut chat, "/w Bob noon"), Ok(bob("noon")));
        chat.open(None);
        chat.set_draft("kept for later");
        chat.lose_focus(0);
        assert_eq!(send(&mut chat, "gg"), Ok(all("gg")), "nothing unseen joins");
        chat.click_name("Bob");
        chat.lose_focus(0);
        assert_eq!(chat.label(), ChatDestination::Player("Bob".into()));
        assert_eq!(send(&mut chat, "gg"), Ok(bob("gg")), "as the prompt says");
    }

    #[test]
    fn errors_keep_the_draft() {
        let mut chat = ChatBox::new();
        chat.open(None);
        chat.set_draft("/w Zed hello");
        assert_eq!(
            chat.submit(&PLAYERS, 0),
            Err(ChatBoxError::UnknownPlayer("Zed".into()))
        );
        chat.set_draft("/w");
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::MissingPlayer));
        chat.set_draft("/w Ann   ");
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::Empty));
        chat.set_draft("hello");
        chat.select_tab(ChatTab::System);
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::ReadOnly));
        chat.select_tab(ChatTab::Pm);
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::NoPmPartner));
        assert_eq!(chat.draft(), "hello");
        chat.select_tab(ChatTab::Allied);
        assert_eq!(
            chat.submit(&PLAYERS, 0).unwrap(),
            ChatSend {
                to: ChatDestination::Allied,
                text: "hello".into()
            }
        );
    }

    #[test]
    fn clicking_a_name_starts_a_pm_on_a_writable_tab() {
        let mut chat = ChatBox::new();
        chat.select_tab(ChatTab::System);
        chat.click_name("Ann");
        assert_eq!(chat.tab(), ChatTab::All);
        assert!(chat.focused());
        assert_eq!(chat.draft(), "/w Ann ");
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
    }

    #[test]
    fn the_box_sits_bottom_left_and_only_its_bottom_row_takes_clicks_when_closed() {
        let mut chat = ChatBox::new();
        let field = BoxRect::new(0, 20, 800, 580);
        chat.push(line(ChatLineKind::Public, Some("Ann"), "hi"), 0);
        let mut closed = chat.layout(field, METRICS, 0);
        closed.fit_rows(1);
        assert!(!closed.full && closed.tabs.is_none());
        assert_eq!(closed.log.y + closed.log.h, closed.button.y - 4);
        assert_eq!((closed.log.h, closed.frame.y), (19, closed.log.y));
        assert_eq!(closed.frame.x, 8);
        assert_eq!(closed.frame.w, CHAT_BOX_WIDTH);
        assert_eq!(closed.button.y + closed.button.h, 20 + 580 - 8);
        assert_eq!(closed.input.y, closed.button.y);
        assert!(closed.input.x > closed.button.x + closed.button.w);
        assert_eq!(closed.input.x + closed.input.w, 8 + CHAT_BOX_WIDTH);
        chat.set_drawn(
            closed,
            vec![(BoxRect::new(8, closed.log.y, 30, 19), "Ann".into())],
        );
        assert_eq!(
            chat.hit(closed.button.x + 2, closed.button.y + 2),
            Some(ChatBoxHit::Button)
        );
        assert_eq!(
            chat.hit(closed.input.x + 2, closed.input.y + 2),
            Some(ChatBoxHit::Input)
        );
        assert_eq!(chat.hit(20, closed.log.y + 2), None);

        chat.toggle_pinned(0);
        let open = chat.layout(field, METRICS, 0);
        let tabs = open.tabs.unwrap();
        assert_eq!(open.lines, CHAT_BOX_HISTORY_LINES);
        assert_eq!(open.frame.y, tabs[0].y);
        assert_eq!(open.frame.y + open.frame.h, closed.frame.y + closed.frame.h);
        assert!(tabs[1].x > tabs[0].x + tabs[0].w);
        chat.set_drawn(
            open,
            vec![(BoxRect::new(8, open.log.y, 30, 19), "Ann".into())],
        );
        assert_eq!(
            chat.hit(tabs[2].x + 2, tabs[2].y + 2),
            Some(ChatBoxHit::Tab(ChatTab::Pm))
        );
        assert_eq!(
            chat.hit(10, open.log.y + 2),
            Some(ChatBoxHit::Name("Ann".into()))
        );
        assert_eq!(chat.hit(300, open.log.y + 2), Some(ChatBoxHit::Frame));
        assert_eq!(chat.hit(700, 100), None);
    }

    #[test]
    fn the_idle_box_takes_no_clicks_and_the_open_box_stays_on_a_small_field() {
        let mut chat = ChatBox::new();
        let field = BoxRect::new(0, 0, 300, 120);
        let idle = chat.layout(field, METRICS, 0);
        assert_eq!(idle.alpha, 0.0);
        chat.set_drawn(idle, Vec::new());
        assert_eq!(chat.hit(idle.input.x + 2, idle.input.y + 2), None);
        chat.toggle_pinned(0);
        let open = chat.layout(field, METRICS, 0);
        assert!(open.frame.y >= 0 && open.frame.x + open.frame.w <= 300 - 8);
        assert!(open.lines >= 1 && open.lines < CHAT_BOX_HISTORY_LINES);
    }

    const FIELD: BoxRect = BoxRect::new(0, 0, 800, 600);

    /// The pinned box with `count` lines from Ann, drawn once.
    fn read_box(count: usize) -> ChatBox {
        let mut chat = ChatBox::new();
        chat.toggle_pinned(0);
        for n in 0..count {
            chat.push(line(ChatLineKind::Public, Some("Ann"), &n.to_string()), 0);
        }
        draw(&mut chat);
        chat
    }

    /// Draws the box as the app does, where every line takes one row.
    fn draw(chat: &mut ChatBox) {
        let mut layout = chat.layout(FIELD, METRICS, 0);
        let rows = chat.lines(chat.tab(), usize::MAX).len();
        layout.set_history(rows, chat.scroll() + chat.fresh());
        chat.set_drawn(layout, Vec::new());
    }

    #[test]
    fn the_wheel_scrolls_back_and_stops_at_the_first_line() {
        let mut chat = read_box(20);
        chat.turn_wheel(1.0);
        assert_eq!(chat.scroll(), 3);
        chat.turn_wheel(-1.0);
        assert_eq!(chat.scroll(), 0);
        chat.turn_wheel(-1.0);
        assert_eq!(chat.scroll(), 0, "nothing is newer than the newest");
        chat.turn_wheel(50.0);
        draw(&mut chat);
        assert_eq!(chat.scroll(), 20 - CHAT_BOX_HISTORY_LINES);
        chat.turn_wheel(f32::NAN);
        chat.turn_wheel(-1.0);
        assert_eq!(chat.scroll(), 20 - CHAT_BOX_HISTORY_LINES - 3);
    }

    #[test]
    fn a_trackpads_small_steps_add_up_to_rows() {
        let mut chat = read_box(20);
        for _ in 0..3 {
            chat.turn_wheel(0.125);
        }
        assert_eq!(chat.scroll(), 1);
    }

    #[test]
    fn page_keys_move_a_boxful_less_a_row() {
        let mut chat = read_box(40);
        chat.page(true);
        assert_eq!(chat.scroll(), CHAT_BOX_HISTORY_LINES - 1);
        chat.page(false);
        assert_eq!(chat.scroll(), 0);
    }

    #[test]
    fn a_new_line_leaves_the_scrolled_history_in_place() {
        let mut chat = read_box(20);
        chat.push(line(ChatLineKind::Public, Some("Ann"), "unscrolled"), 0);
        assert_eq!(chat.fresh(), 0);
        chat.turn_wheel(1.0);
        draw(&mut chat);
        chat.push(line(ChatLineKind::System, None, "on another tab"), 0);
        assert_eq!(chat.fresh(), 0);
        chat.push(line(ChatLineKind::Public, Some("Bob"), "new"), 0);
        assert_eq!(chat.fresh(), 1);
        draw(&mut chat);
        assert_eq!((chat.scroll(), chat.fresh()), (4, 0));
        chat.show_newest();
        assert_eq!(chat.scroll(), 0);
    }

    #[test]
    fn another_tab_closing_the_box_and_sending_show_the_newest_lines() {
        let mut chat = read_box(20);
        chat.turn_wheel(1.0);
        chat.select_tab(ChatTab::All);
        assert_eq!(chat.scroll(), 3, "the same tab stays where it was");
        chat.select_tab(ChatTab::Pm);
        assert_eq!(chat.scroll(), 0);

        chat.turn_wheel(1.0);
        chat.toggle_pinned(0);
        assert_eq!(chat.scroll(), 0);

        let mut chat = read_box(20);
        chat.open(None);
        chat.turn_wheel(1.0);
        chat.set_draft("hi");
        chat.submit(&PLAYERS, 0).unwrap();
        assert!(chat.full(0), "still pinned");
        assert_eq!(chat.scroll(), 0);
    }

    fn bar(chat: &ChatBox) -> Option<ScrollBar> {
        chat.layout.unwrap().bar
    }

    #[test]
    fn a_scrollbar_shows_once_the_history_is_longer_than_the_box() {
        assert_eq!(bar(&read_box(CHAT_BOX_HISTORY_LINES)), None);
        let mut chat = read_box(CHAT_BOX_HISTORY_LINES * 2);
        let ScrollBar { track, thumb, most } = bar(&chat).unwrap();
        let log = chat.layout.unwrap().log;
        assert_eq!(most, CHAT_BOX_HISTORY_LINES);
        assert_eq!(track.x + track.w, log.x + log.w - 1);
        assert_eq!(thumb.h, track.h / 2, "half of it shows");
        assert_eq!(thumb.y + thumb.h, track.y + track.h, "at the newest line");
        assert_eq!(chat.hit(thumb.x + 2, thumb.y + 2), Some(ChatBoxHit::Bar));
        chat.turn_wheel(90.0);
        draw(&mut chat);
        assert_eq!(bar(&chat).unwrap().thumb.y, track.y, "at the first line");
        let long = bar(&read_box(CHAT_BOX_SCROLLBACK)).unwrap();
        assert_eq!(long.thumb.h, CHAT_BOX_THUMB_MIN_H);
    }

    #[test]
    fn the_thumb_drags_the_history_and_holds_the_box_open() {
        let mut chat = ChatBox::new();
        chat.set_hovered(true, 0);
        for n in 0..40 {
            chat.push(line(ChatLineKind::Public, Some("Ann"), &n.to_string()), 0);
        }
        draw(&mut chat);
        let ScrollBar { track, thumb, most } = bar(&chat).unwrap();
        let grab = thumb.y + 5;
        chat.press_bar(grab);
        assert!(chat.dragging());
        assert_eq!(chat.scroll(), 0, "a press alone moves nothing");
        let room = track.h - thumb.h;
        chat.point_at(thumb.x + 300, grab - room / 2, 0);
        assert!(chat.full(0), "held outside the box");
        assert!(chat.scroll().abs_diff(most / 2) <= 1);
        chat.point_at(thumb.x, -500, 0);
        assert_eq!(chat.scroll(), most);
        chat.point_at(700, 5000, 0);
        assert_eq!(chat.scroll(), 0);
        assert!(chat.release_bar(0) && !chat.dragging());
        assert!(!chat.full(0), "let go outside the box");
        assert!(!chat.release_bar(0));
    }

    #[test]
    fn a_press_beside_the_thumb_pages_that_way() {
        let mut chat = read_box(40);
        let track = bar(&chat).unwrap().track;
        chat.press_bar(track.y + 1);
        assert!(!chat.dragging());
        assert_eq!(chat.scroll(), CHAT_BOX_HISTORY_LINES - 1);
        draw(&mut chat);
        chat.press_bar(track.y + track.h - 1);
        assert_eq!(chat.scroll(), 0);
    }

    #[test]
    fn rows_are_kept_per_line_until_the_width_or_font_changes() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::Public, Some("Ann"), "a"), 0);
        chat.push(line(ChatLineKind::System, None, "b"), 0);
        chat.push(line(ChatLineKind::Public, Some("Ann"), "c"), 0);
        let rows = |chat: &ChatBox, key| -> Vec<(usize, usize)> {
            let lines = chat.counted_lines(ChatTab::All, key);
            lines.iter().map(|(at, _, rows)| (*at, *rows)).collect()
        };
        assert_eq!(rows(&chat, [1; 3]), [(0, 0), (2, 0)]);
        chat.set_rows([1; 3], &[(0, 2), (2, 1)]);
        chat.push(line(ChatLineKind::Public, Some("Ann"), "d"), 0);
        assert_eq!(rows(&chat, [1; 3]), [(0, 2), (2, 1), (3, 0)]);
        assert_eq!(rows(&chat, [2; 3]), [(0, 0), (2, 0), (3, 0)]);
        for _ in 0..CHAT_BOX_SCROLLBACK - 2 {
            chat.push(line(ChatLineKind::Public, Some("Ann"), "e"), 0);
        }
        assert_eq!(rows(&chat, [1; 3])[0], (0, 1), "each line keeps its own");
    }

    #[test]
    fn mute_commands_hide_a_player_and_bring_them_back() {
        let mut chat = ChatBox::new();
        chat.set_own_name("Me");
        chat.open(None);
        chat.set_draft("/mute bobby tables ");
        assert!(matches!(
            chat.destination(&PLAYERS),
            ChatDestination::Mute { on: true, .. }
        ));
        let sent = chat.submit(&PLAYERS, 0).unwrap();
        let bobby = |on| ChatDestination::Mute {
            name: "Bobby Tables".into(),
            on,
        };
        assert_eq!(sent.to, bobby(true));
        assert!(chat.is_muted("Bobby Tables") && !chat.is_muted("Bob"));
        assert_eq!(chat.draft(), "");
        chat.open(None);
        // They may have left the match since.
        chat.set_draft("/unmute Bobby Tables");
        assert_eq!(chat.submit(&[], 0).unwrap().to, bobby(false));
        assert!(!chat.is_muted("Bobby Tables"));
    }

    #[test]
    fn a_mute_command_that_names_no_one_says_so_and_sends_nothing() {
        let mut chat = ChatBox::new();
        chat.set_own_name("Me");
        chat.open(None);
        for (draft, error) in [
            ("/mute", ChatBoxError::MuteNoName),
            ("/unmute ", ChatBoxError::MuteNoName),
            ("/mute me", ChatBoxError::MuteYourself),
            ("/mute Zed", ChatBoxError::UnknownPlayer("Zed".into())),
            ("/unmute Bob", ChatBoxError::NotMuted("Bob".into())),
        ] {
            chat.set_draft(draft);
            assert_eq!(chat.submit(&PLAYERS, 0), Err(error), "{draft}");
        }
    }

    #[test]
    fn a_name_mutes_and_unmutes_but_never_your_own() {
        let mut chat = ChatBox::new();
        chat.set_own_name("Me");
        assert_eq!(chat.toggle_mute("Bob"), Some(true));
        assert_eq!(chat.toggle_mute("bob"), Some(false));
        assert_eq!(chat.toggle_mute("me"), None);
        assert!(!chat.is_muted("Me"));
    }

    /// A network match's box, hovered, with a menu opened on Bob at (x, y).
    fn menu_box(x: i32, y: i32) -> ChatBox {
        let mut chat = ChatBox::new();
        chat.set_modes(true, false);
        chat.set_own_name("Me");
        chat.set_hovered(true, 0);
        assert!(chat.open_menu("Bob", x, y, true));
        draw(&mut chat);
        chat
    }

    fn centre(rect: BoxRect) -> (i32, i32) {
        (rect.x + rect.w / 2, rect.y + rect.h / 2)
    }

    #[test]
    fn a_names_menu_offers_a_pm_a_mute_and_a_friend_over_the_log() {
        let mut chat = menu_box(60, 480);
        assert_eq!(chat.menu_name(), Some("Bob"));
        let layout = chat.layout(FIELD, METRICS, 0);
        let menu = layout.menu.unwrap();
        let entries = menu.entries.map(Option::unwrap);
        let actions = entries.map(|(action, _)| action);
        let all = [NameAction::Message, NameAction::Mute, NameAction::AddFriend];
        assert_eq!(actions, all);
        for (action, rect) in entries {
            let (x, y) = centre(rect);
            assert_eq!(chat.hit(x, y), Some(ChatBoxHit::Menu(action)));
            chat.point_at(x, y, 0);
            assert_eq!(chat.menu_over(), Some(action));
        }
        let (x, y) = centre(menu.title);
        assert_eq!(chat.hit(x, y), Some(ChatBoxHit::Frame));
        chat.point_at(x, y, 0);
        assert_eq!(chat.menu_over(), None);
    }

    #[test]
    fn a_names_menu_stays_inside_the_log() {
        for (x, y) in [(8, 0), (60, 590), (487, 480), (60, 480)] {
            let layout = menu_box(x, y).layout(FIELD, METRICS, 0);
            let (menu, log) = (layout.menu.unwrap().frame, layout.log);
            assert!(menu.x >= log.x && menu.y >= log.y, "{x},{y}: {menu:?}");
            assert!(menu.x + menu.w <= log.x + log.w, "{x},{y}: {menu:?}");
            assert!(menu.y + menu.h <= log.y + log.h, "{x},{y}: {menu:?}");
        }
    }

    #[test]
    fn only_a_mute_is_offered_where_nothing_can_be_typed() {
        let mut chat = menu_box(60, 480);
        chat.set_modes(false, false);
        assert!(chat.open_menu("Bob", 60, 480, false));
        let menu = chat.layout(FIELD, METRICS, 0).menu.unwrap();
        let entries: Vec<_> = menu.entries.iter().flatten().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, NameAction::Mute);
        assert!(menu.frame.contains(entries[0].1.x, entries[0].1.y));
    }

    #[test]
    fn your_own_name_has_no_menu() {
        let mut chat = ChatBox::new();
        chat.set_own_name("Me");
        assert!(!chat.open_menu("me", 60, 480, true));
        assert_eq!(chat.menu_name(), None);
    }

    #[test]
    fn an_open_menu_keeps_the_box_open_until_it_closes() {
        let mut chat = menu_box(60, 480);
        chat.point_at(700, 100, 5);
        assert!(chat.full(5));
        assert_eq!(chat.close_menu(9).as_deref(), Some("Bob"));
        assert!(!chat.full(9));
        assert_eq!(chat.close_menu(9), None);
    }

    #[test]
    fn whatever_moves_the_log_closes_the_menu() {
        let moves: [(&str, fn(&mut ChatBox)); 7] = [
            ("wheel", |chat| chat.turn_wheel(1.0)),
            ("page", |chat| chat.page(true)),
            ("newest", ChatBox::show_newest),
            ("bar", |chat| chat.press_bar(0)),
            ("tab", |chat| chat.select_tab(ChatTab::Pm)),
            ("typing", |chat| chat.open(None)),
            ("hidden", ChatBox::clear_drawn),
        ];
        for (what, act) in moves {
            let mut chat = menu_box(60, 480);
            act(&mut chat);
            assert_eq!(chat.menu_name(), None, "{what}");
        }
    }
}
