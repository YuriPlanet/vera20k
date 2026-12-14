//! VERA's experimental in-match chat box: the tabbed box at the bottom left of
//! the match screen that the Experimental option "New chat box" turns on.
//! gamemd has no such box; with the option off the native MessageList
//! ([`crate::ui::messages`]) is the only chat.
//!
//! This is the box's model: its lines, tabs, unread counts, per-player mute,
//! the destination label and the `/w`, `/pm` and `/r` commands, and whether it
//! shows in full or idle. Pure: the clock (`now_ms`) and the local time of
//! day (`clock_min`) are injected, and drawing, keys and sending are the app's.
//!
//! ## Dependency rules
//! - ui/ module: std only — no render/, assets/, audio/, net/.

use std::collections::{BTreeSet, VecDeque};

/// How many lines the box keeps, over all tabs; the oldest drops first.
pub const CHAT_BOX_SCROLLBACK: usize = 200;
/// Lines the idle box shows, and the full box's log, at the normal height.
pub const CHAT_BOX_IDLE_LINES: usize = 5;
/// Lines the log shows once the expand button has made it taller.
pub const CHAT_BOX_TALL_LINES: usize = 12;
/// How long the full box stays after a send or a cancel before it goes idle.
pub const CHAT_BOX_IDLE_DELAY_MS: u64 = 3_000;
/// The box's size limits in pixels, and its starting size.
pub const CHAT_BOX_MIN_SIZE: (i32, i32) = (260, 120);
pub const CHAT_BOX_MAX_SIZE: (i32, i32) = (720, 520);
pub const CHAT_BOX_DEFAULT_SIZE: (i32, i32) = (380, 170);

/// A tab of the box, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ChatTab {
    /// Every player's chat, allied and private lines included; no system lines.
    #[default]
    All,
    /// Chat sent to the player's team.
    Allied,
    /// The read-only log of system and game messages.
    System,
    /// The player's private messages with every player.
    Pm,
}

impl ChatTab {
    pub const ALL: [ChatTab; 4] = [ChatTab::All, ChatTab::Allied, ChatTab::System, ChatTab::Pm];

    pub fn index(self) -> usize {
        match self {
            ChatTab::All => 0,
            ChatTab::Allied => 1,
            ChatTab::System => 2,
            ChatTab::Pm => 3,
        }
    }

    /// Whether the input takes text on this tab.
    pub fn writable(self) -> bool {
        self != ChatTab::System
    }

    /// The tab's accent colour, on its label and on its lines elsewhere.
    pub fn accent(self) -> [f32; 3] {
        match self {
            ChatTab::All => [0.92, 0.92, 0.92],
            ChatTab::Allied => [0.45, 0.85, 0.45],
            ChatTab::System => [0.95, 0.80, 0.35],
            ChatTab::Pm => [0.85, 0.55, 0.95],
        }
    }
}

/// What a line is, which decides the tabs it shows on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatLineKind {
    /// Player chat sent to everyone.
    Public,
    /// Player chat sent to allies.
    Allied,
    /// A private message the player received.
    PmFrom,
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
            (ChatLineKind::PmFrom | ChatLineKind::PmTo { .. }, ChatTab::Pm) => true,
            _ => false,
        }
    }

    /// The tab whose accent marks the line, or None for plain public chat.
    pub fn accent_tab(&self) -> Option<ChatTab> {
        match self {
            ChatLineKind::Public => None,
            ChatLineKind::Allied => Some(ChatTab::Allied),
            ChatLineKind::PmFrom | ChatLineKind::PmTo { .. } => Some(ChatTab::Pm),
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
    /// The dimmed timestamp in front of the line, `HH:MM`.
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
    /// The PM tab with no one to message yet.
    NoPartner,
    /// The System tab.
    ReadOnly,
}

/// Why a typed line was not sent; the app shows it on the System tab and
/// keeps the typed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatBoxError {
    /// `/w` or `/pm` named no player in the match.
    UnknownPlayer(String),
    /// `/w` or `/pm` without a name.
    MissingPlayer,
    /// `/r` with no one to reply to.
    NoReplyTarget,
    /// Plain text on the PM tab with no one messaged yet.
    NoPmPartner,
    /// Text typed on the System tab.
    ReadOnly,
    /// Nothing to send after the command.
    Empty,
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
}

fn command(draft: &str) -> Option<Command<'_>> {
    let rest = draft.strip_prefix('/')?;
    let (word, tail) = match rest.find(' ') {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, ""),
    };
    match word.to_ascii_lowercase().as_str() {
        "w" | "pm" => Some(Command::Whisper(tail)),
        "r" => Some(Command::Reply(tail)),
        _ => None,
    }
}

/// The player that `rest` starts with, by the longest name followed by a
/// space or the end, ignoring case, and the text after it.
fn match_player<'a, 'p>(rest: &'a str, players: &[&'p str]) -> Option<(&'p str, &'a str)> {
    let rest = rest.trim_start();
    let mut best: Option<(&'p str, &'a str)> = None;
    for &name in players {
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

/// The box: its log, tabs and whether it shows in full.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatBox {
    lines: VecDeque<ChatLine>,
    tab: ChatTab,
    unread: [u32; 4],
    /// Muted player names, lower-case.
    muted: BTreeSet<String>,
    /// Who last sent the player a PM, for `/r`.
    reply_to: Option<String>,
    /// Who the player last messaged or replied to, for the PM tab.
    partner: Option<String>,
    /// The input has focus: typing goes to the box and game hotkeys pause.
    focused: bool,
    /// After a send or cancel, the full box stays until this time.
    full_until_ms: Option<u64>,
    tall: bool,
    size: (i32, i32),
    draft: String,
}

impl Default for ChatBox {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatBox {
    pub fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            tab: ChatTab::All,
            unread: [0; 4],
            muted: BTreeSet::new(),
            reply_to: None,
            partner: None,
            focused: false,
            full_until_ms: None,
            tall: false,
            size: CHAT_BOX_DEFAULT_SIZE,
            draft: String::new(),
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

    /// Whether the full box shows, with its tabs and a solid background;
    /// otherwise it is idle: the last lines, the input bar and click-through.
    pub fn full(&self, now_ms: u64) -> bool {
        self.focused || self.full_until_ms.is_some_and(|until| now_ms < until)
    }

    pub fn tall(&self) -> bool {
        self.tall
    }

    pub fn toggle_tall(&mut self) {
        self.tall = !self.tall;
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// The resize grip: the box keeps its bottom-left corner and takes the
    /// new size within the limits.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.size = (
            width.clamp(CHAT_BOX_MIN_SIZE.0, CHAT_BOX_MAX_SIZE.0),
            height.clamp(CHAT_BOX_MIN_SIZE.1, CHAT_BOX_MAX_SIZE.1),
        );
    }

    /// How many lines the log shows now.
    pub fn line_count(&self, now_ms: u64) -> usize {
        if self.tall && self.full(now_ms) {
            CHAT_BOX_TALL_LINES
        } else {
            CHAT_BOX_IDLE_LINES
        }
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    pub fn set_draft(&mut self, draft: impl Into<String>) {
        self.draft = draft.into();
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

    /// Adds a line unless its sender is muted (system lines always show).
    /// Tabs other than the one in view that show it count it as unread.
    pub fn push(&mut self, line: ChatLine) -> bool {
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
        for tab in ChatTab::ALL {
            if tab != self.tab && line.kind.shows_on(tab) {
                self.unread[tab.index()] = self.unread[tab.index()].saturating_add(1);
            }
        }
        if self.lines.len() == CHAT_BOX_SCROLLBACK {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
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

    /// Shows `tab` and clears its unread count.
    pub fn select_tab(&mut self, tab: ChatTab) {
        self.tab = tab;
        self.unread[tab.index()] = 0;
    }

    /// A chat key or a click on the input bar: the full box, focused, on
    /// `tab`, or on the last tab used when None.
    pub fn open(&mut self, tab: Option<ChatTab>) {
        self.select_tab(tab.unwrap_or(self.tab));
        self.focused = true;
        self.full_until_ms = None;
    }

    /// A click on a player's name: a PM to them, ready to type.
    pub fn click_name(&mut self, name: &str) {
        let keep_tab = if self.tab.writable() {
            self.tab
        } else {
            ChatTab::All
        };
        self.open(Some(keep_tab));
        self.draft = format!("/w {name} ");
    }

    /// Escape: the input loses focus and the draft goes; the full box stays
    /// a moment, then goes idle.
    pub fn cancel(&mut self, now_ms: u64) {
        self.draft.clear();
        self.unfocus(now_ms);
    }

    fn unfocus(&mut self, now_ms: u64) {
        self.focused = false;
        self.full_until_ms = Some(now_ms.saturating_add(CHAT_BOX_IDLE_DELAY_MS));
    }

    /// The label in front of the input for the current draft and tab, which
    /// follows a `/w Name ` or `/r ` as it is typed.
    pub fn destination(&self, players: &[&str]) -> ChatDestination {
        match command(&self.draft) {
            Some(Command::Whisper(rest)) => {
                if let Some((name, _)) = match_player(rest, players) {
                    return ChatDestination::Player(name.to_string());
                }
            }
            Some(Command::Reply(_)) => {
                if let Some(name) = &self.reply_to {
                    return ChatDestination::Player(name.clone());
                }
            }
            None => {}
        }
        match self.tab {
            ChatTab::All => ChatDestination::All,
            ChatTab::Allied => ChatDestination::Allied,
            ChatTab::System => ChatDestination::ReadOnly,
            ChatTab::Pm => match &self.partner {
                Some(name) => ChatDestination::Player(name.clone()),
                None => ChatDestination::NoPartner,
            },
        }
    }

    /// Enter: where the draft goes and its text. On success the draft clears
    /// and the input loses focus; on an error the draft stays, focused.
    /// `players` are the other players' names in the match.
    pub fn submit(&mut self, players: &[&str], now_ms: u64) -> Result<ChatSend, ChatBoxError> {
        let send = self.parse(players)?;
        if let ChatDestination::Player(name) = &send.to {
            self.partner = Some(name.clone());
        }
        self.draft.clear();
        self.unfocus(now_ms);
        Ok(send)
    }

    fn parse(&self, players: &[&str]) -> Result<ChatSend, ChatBoxError> {
        let (to, text) = match command(&self.draft) {
            Some(Command::Whisper(rest)) => {
                if rest.trim().is_empty() {
                    return Err(ChatBoxError::MissingPlayer);
                }
                let (name, text) = match_player(rest, players).ok_or_else(|| {
                    let word = rest.split_whitespace().next().unwrap_or_default();
                    ChatBoxError::UnknownPlayer(word.to_string())
                })?;
                (ChatDestination::Player(name.to_string()), text)
            }
            Some(Command::Reply(text)) => {
                let name = self.reply_to.clone().ok_or(ChatBoxError::NoReplyTarget)?;
                (ChatDestination::Player(name), text)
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
        assert!(ChatTab::ALL[..2].iter().all(|&tab| !system.shows_on(tab)));
        assert!(!system.shows_on(ChatTab::Pm));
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
    fn tabs_out_of_view_count_unread_until_opened() {
        let mut chat = ChatBox::new();
        chat.push(line(ChatLineKind::Allied, Some("Ann"), "go"));
        chat.push(line(ChatLineKind::System, None, "Bob left"));
        assert_eq!(chat.unread(ChatTab::All), 0);
        assert_eq!(chat.unread(ChatTab::Allied), 1);
        assert_eq!(chat.unread(ChatTab::System), 1);
        chat.select_tab(ChatTab::Allied);
        assert_eq!(chat.unread(ChatTab::Allied), 0);
        chat.push(line(ChatLineKind::Public, Some("Bob"), "gg"));
        assert_eq!(chat.unread(ChatTab::All), 1);
    }

    #[test]
    fn a_muted_player_is_hidden_but_system_lines_stay() {
        let mut chat = ChatBox::new();
        chat.set_muted("BOB", true);
        assert!(!chat.push(line(ChatLineKind::Public, Some("Bob"), "spam")));
        assert!(!chat.push(line(ChatLineKind::PmFrom, Some("bob"), "spam")));
        assert!(chat.push(line(ChatLineKind::System, Some("Bob"), "Bob left")));
        assert!(chat.lines(ChatTab::All, 10).is_empty());
        chat.set_muted("Bob", false);
        assert!(chat.push(line(ChatLineKind::Public, Some("Bob"), "sorry")));
    }

    #[test]
    fn lines_are_the_tabs_newest_oldest_first_and_scrollback_is_bounded() {
        let mut chat = ChatBox::new();
        for n in 0..CHAT_BOX_SCROLLBACK + 3 {
            chat.push(line(ChatLineKind::Public, Some("Ann"), &n.to_string()));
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
    fn reply_goes_to_the_last_pm_sender() {
        let mut chat = ChatBox::new();
        chat.open(None);
        chat.set_draft("/r hi");
        assert_eq!(chat.submit(&PLAYERS, 0), Err(ChatBoxError::NoReplyTarget));
        assert_eq!(chat.draft(), "/r hi");
        assert!(chat.focused());
        chat.push(line(ChatLineKind::PmFrom, Some("Ann"), "psst"));
        assert_eq!(
            chat.destination(&PLAYERS),
            ChatDestination::Player("Ann".into())
        );
        let send = chat.submit(&PLAYERS, 0).unwrap();
        assert_eq!(send.to, ChatDestination::Player("Ann".into()));
        assert_eq!(send.text, "hi");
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
    fn the_full_box_returns_to_idle_after_a_delay() {
        let mut chat = ChatBox::new();
        assert!(!chat.full(0));
        chat.open(Some(ChatTab::Allied));
        assert!(chat.full(0) && chat.focused());
        chat.cancel(1_000);
        assert!(!chat.focused());
        assert!(chat.full(1_000 + CHAT_BOX_IDLE_DELAY_MS - 1));
        assert!(!chat.full(1_000 + CHAT_BOX_IDLE_DELAY_MS));
        chat.open(None);
        assert_eq!(chat.tab(), ChatTab::Allied);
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
    fn expand_and_resize_stay_within_limits() {
        let mut chat = ChatBox::new();
        chat.resize(10, 10_000);
        assert_eq!(chat.size(), (CHAT_BOX_MIN_SIZE.0, CHAT_BOX_MAX_SIZE.1));
        chat.toggle_tall();
        assert_eq!(chat.line_count(0), CHAT_BOX_IDLE_LINES);
        chat.open(None);
        assert_eq!(chat.line_count(0), CHAT_BOX_TALL_LINES);
    }
}
