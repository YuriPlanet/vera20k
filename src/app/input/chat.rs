//! In-battle multiplayer chat: the key pre-hook `0x0055E420` that Process_Command
//! (`0x0055DEE0`) calls first, the chat mask `0xA8D108[8]` that dialog 0x73's
//! chat boxes write, and the chat packet `0x0C`'s send and receive.
//!
//! The MessageList edit itself is `ui::messages`. A send queues
//! [`NetworkSendRequest::Chat`](crate::app::match_runtime::session::NetworkSendRequest),
//! which `lan_service`'s match-request drain sends as packet `0x0C`; a
//! received `0x0C` comes through `lan_service`'s global demux to
//! [`receive_packet`].
//!
//! With an own beacon selected, the same three keys open a hidden beacon
//! edit instead (`0x0055E4F0..0x0055E5F8`): the typed text, with a `_`
//! cursor, is written into the selected beacon's label as it changes
//! (`0x0055E642..0x0055E734`) and Enter sends it as the label
//! (`0x0055E77B..0x0055E7AE`), not as a line. VERA also writes the label
//! after committed input-method text; native's head loop
//! (`0x0055E42C..0x0055E465`) leaves that to the next key.
//!
//! Online page, reply and status commands stay local during battle. Match
//! whole words so the short reply command leaves `/resume` available to
//! [`pause_command`]. Typed text arrives as the
//! key event's text, every UTF-16 unit of it, and input-method text through
//! [`commit_text`]. Native WM_CHAR delivers one ANSI byte per character
//! (`0x0054F56C`), and Shift/Ctrl+Backspace delete twice or append `0x7F`
//! there; VERA deletes once.
//!
//! ## Dependency rules
//! - `Layer::Messages`: may depend on `Leaf`, `Match`, `Services`, `Render`,
//!   `Ui`, `Audio`, `I18n` and simulation/rules crates; never `Input`,
//!   `Presentation`, `Menus`, `Pages`, `Navigation`, or `Entry`.

use crate::app::input::messages::{MatchMessagesState, MessageCtx};
use crate::app::match_runtime::beacons::{self, BeaconManager, BeaconTarget};
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::strings::Strings;
use crate::app::types::{ImeState, ImeTarget, InGameKeyEdge};
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::sim::intern::InternedId;
use crate::sim::skirmish_cheats::SkirmishCheat;
use crate::ui::chat_box::{
    ChatBoxError, ChatBoxHit, ChatDestination, ChatLineKind, ChatSend, ChatTab, NameAction,
};
use crate::ui::messages::{EditInput, EditKey};
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Plain-data side effects produced by a pure in-match chat step
/// (`Layer::Messages`) for higher layers (`Entry`) to apply.
#[derive(Debug, Default)]
pub struct ChatEffects {
    pub sounds: UiSounds,
    /// Radar events from beacon label broadcasts (`(rx, ry)`).
    pub radar_events: Vec<(u16, u16)>,
    /// Whole-line `/pause` (`true`) or `/resume` (`false`) commands typed in
    /// network chat, for `pause_menu::chat_command`.
    pub pause_commands: Vec<bool>,
    /// Offline skirmish slash commands to execute (e.g. `/money 10000`, `/spawn ...`).
    pub skirmish_commands: Vec<String>,
    /// Open chat lines typed by a drop-in live spectator, sent through the lobby.
    pub watcher_chats: Vec<String>,
    /// True when opening skirmish chat or pressing Esc with a skirmish spawn
    /// armed should cancel the armed spawn order.
    pub cancel_skirmish_spawn: bool,
    /// VERA's chat box: players to put on the online service's buddy list.
    pub add_friends: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SpawnOrder {
    type_id: String,
    count: u16,
    target_house: Option<String>,
    target_label: Option<String>,
}

impl SpawnOrder {
    pub fn new(type_id: String, count: u16) -> Self {
        Self {
            type_id,
            count,
            target_house: None,
            target_label: None,
        }
    }

    pub fn new_for_house(
        type_id: String,
        count: u16,
        target_house: Option<String>,
        target_label: Option<String>,
    ) -> Self {
        Self {
            type_id,
            count,
            target_house,
            target_label,
        }
    }

    pub fn type_id(&self) -> &str {
        &self.type_id
    }

    pub fn count(&self) -> u16 {
        self.count
    }

    pub fn target_house(&self) -> Option<&str> {
        self.target_house.as_deref()
    }

    pub fn target_label(&self) -> Option<&str> {
        self.target_label.as_deref()
    }
}

/// Armed map-spawn cancellation via `Escape` applies in both offline Skirmish
/// and offline Campaign (where the Cheat Panel can arm map spawns).
pub fn spawn_cancel_allowed(
    mode: SessionMode,
    replay_playback: bool,
    frame_stopped: bool,
    paused: bool,
    campaign_locked: bool,
    outcome_wait_pending: bool,
) -> bool {
    matches!(mode, SessionMode::Skirmish | SessionMode::Campaign)
        && !replay_playback
        && !frame_stopped
        && !paused
        && !campaign_locked
        && !outcome_wait_pending
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiLevel {
    Easy,
    Normal,
    Hard,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SkirmishCommand {
    Help,
    TogglePanel,
    Apply(SkirmishCheat),
    Place(SpawnOrder),
    /// `/ai [easy|normal|hard] [computer]`: no level lists the computers.
    Ai {
        level: Option<AiLevel>,
        house: Option<String>,
    },
    /// `/money` without an amount toggles infinite money.
    ToggleMoney,
    /// `/build`: toggles instant build.
    ToggleBuild,
    /// `/build anywhere [open|close]` (or `/buildanywhere`): sets or toggles
    /// the trainer's build-anywhere switch; None toggles.
    BuildAnywhere(Option<bool>),
    /// `/reveal`: toggles persistent full-map visibility.
    ToggleReveal,
    /// `/power`: toggles infinite power for the local house.
    TogglePower,
    /// `/repair`: toggles automatic repair of the local house's structures.
    ToggleRepair,
    /// `/ai income <pct>`: scales a computer house's deposit income.
    AiIncome(u16),
    /// `/ore`: toggles the trainer's infinite ore.
    ToggleOre,
    /// `/elite`: promotes the selected units to Elite.
    Elite,
}

/// The open/close words `/build anywhere` accepts, in English and Chinese.
fn parse_on_off(word: &str) -> Result<bool, &'static str> {
    match word.to_ascii_lowercase().as_str() {
        "open" | "on" | "yes" | "1" | "开" => Ok(true),
        "close" | "off" | "no" | "0" | "关" => Ok(false),
        _ => Err("VERA:CheatUsage"),
    }
}

pub fn parse_skirmish_command(line: &str) -> Result<SkirmishCommand, &'static str> {
    const USAGE: &str = "VERA:CheatUsage";
    let mut words = line.split_ascii_whitespace();
    let name = words
        .next()
        .and_then(|word| word.strip_prefix('/'))
        .ok_or(USAGE)?;
    let command = if name.eq_ignore_ascii_case("help") {
        SkirmishCommand::Help
    } else if name.eq_ignore_ascii_case("cheats") || name.eq_ignore_ascii_case("cheat") {
        SkirmishCommand::TogglePanel
    } else if name.eq_ignore_ascii_case("spysat") {
        SkirmishCommand::Apply(SkirmishCheat::SpySat)
    } else if name.eq_ignore_ascii_case("money") {
        match words.next() {
            Some(amount) => {
                SkirmishCommand::Apply(SkirmishCheat::Money(amount.parse().map_err(|_| USAGE)?))
            }
            None => SkirmishCommand::ToggleMoney,
        }
    } else if name.eq_ignore_ascii_case("build") || name.eq_ignore_ascii_case("instantbuild") {
        match words.next() {
            None => SkirmishCommand::ToggleBuild,
            Some(word) if word.eq_ignore_ascii_case("anywhere") => {
                SkirmishCommand::BuildAnywhere(words.next().map(parse_on_off).transpose()?)
            }
            Some(_) => return Err(USAGE),
        }
    } else if name.eq_ignore_ascii_case("buildanywhere") {
        SkirmishCommand::BuildAnywhere(words.next().map(parse_on_off).transpose()?)
    } else if name.eq_ignore_ascii_case("power") || name.eq_ignore_ascii_case("infinitepower") {
        SkirmishCommand::TogglePower
    } else if name.eq_ignore_ascii_case("repair") || name.eq_ignore_ascii_case("autorepair") {
        SkirmishCommand::ToggleRepair
    } else if name.eq_ignore_ascii_case("reveal")
        || name.eq_ignore_ascii_case("map")
        || name.eq_ignore_ascii_case("fullmap")
    {
        SkirmishCommand::ToggleReveal
    } else if name.eq_ignore_ascii_case("spawn") || name.eq_ignore_ascii_case("rhino") {
        let type_id = if name.eq_ignore_ascii_case("rhino") {
            "HTNK"
        } else {
            words.next().ok_or(USAGE)?
        };
        let count = words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
        SkirmishCommand::Place(SpawnOrder::new(type_id.to_owned(), count))
    } else if name.eq_ignore_ascii_case("ai") {
        let first = words.next();
        if first.is_some_and(|word| word.eq_ignore_ascii_case("income")) {
            let pct = words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
            SkirmishCommand::AiIncome(pct)
        } else {
            let level = first
                .map(|word| match word.to_ascii_lowercase().as_str() {
                    "easy" | "简单" => Ok(AiLevel::Easy),
                    "normal" | "普通" => Ok(AiLevel::Normal),
                    "hard" | "困难" => Ok(AiLevel::Hard),
                    _ => Err(USAGE),
                })
                .transpose()?;
            SkirmishCommand::Ai {
                level,
                house: words.next().map(str::to_owned),
            }
        }
    } else if name.eq_ignore_ascii_case("ore") {
        SkirmishCommand::ToggleOre
    } else if name.eq_ignore_ascii_case("elite") || name.eq_ignore_ascii_case("promote") {
        SkirmishCommand::Elite
    } else {
        return Err(USAGE);
    };
    if words.next().is_some() {
        return Err(USAGE);
    }
    Ok(command)
}

/// `[0xABCE18]`: who the open line goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatTarget {
    #[default]
    None,
    /// Local messages and cheat commands in an offline skirmish.
    Skirmish,
    /// 1, Enter: the Houses whose chat-mask byte is set.
    Listeners,
    /// 2, Backspace or Home: allies.
    Allies,
    /// 3, `\` or End: everyone.
    All,
    /// VERA: the experimental chat box's line, which goes where its tab or
    /// command says ([`crate::ui::chat_box`]).
    Box,
    /// Open chat typed by a drop-in live spectator (routed via the lobby).
    Watcher,
}

impl ChatTarget {
    fn online_chat(self, mode: SessionMode) -> bool {
        self == Self::Watcher
            || (mode == SessionMode::Wol
                && matches!(self, Self::All | Self::Allies | Self::Listeners))
    }
}

/// The chat target and the chat mask. Init_Game (`0x0052CAC8`) and
/// Post_Map_Init (`0x00686B08`) set every mask byte, so a new scenario
/// starts from `default()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatState {
    target: ChatTarget,
    /// Indexed by House array index. Dialog 0x73 writes it (`0x006582C3`);
    /// the local player's own byte is never written there.
    muted: std::collections::BTreeSet<usize>,
    /// Local toggle suppressing incoming live spectator (`watcher_chat`) lines.
    mute_watchers: bool,
    /// Locks the kind of the full line when the editor starts emitting chunks.
    overflow: Option<LineKind>,
    /// A possible lobby command split inside the first word.
    held_word: String,
    /// A dropped separator or clipped glyph exposed a command in the
    /// current edit. Deleting all of that edit also erases this decision.
    clipped_command: bool,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            target: ChatTarget::None,
            muted: Default::default(),
            mute_watchers: false,
            overflow: None,
            held_word: String::new(),
            clipped_command: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Message,
    Command,
}

#[derive(Debug, PartialEq, Eq)]
enum SkirmishPost {
    Message(String),
    Command(String),
    CommandTooLong,
}

#[derive(Debug, PartialEq, Eq)]
enum WatcherPost {
    Message(String),
    SetMuted(bool),
}

impl ChatState {
    /// Where the open edit's line goes.
    pub fn target(&self) -> ChatTarget {
        self.target
    }
}

impl ChatState {
    fn begin_line(&mut self, target: ChatTarget) {
        self.target = target;
        self.overflow = None;
        self.held_word.clear();
        self.clipped_command = false;
    }

    /// The first chunk determines whether this whole input is chat or a slash
    /// command. An overflowing command cannot execute from a partial line.
    fn skirmish_post(&mut self, result: EditInput) -> Option<SkirmishPost> {
        let (line, more) = match result {
            EditInput::Sent(line) => (line, false),
            EditInput::Overflowed(line) => (line, true),
            EditInput::Ended => {
                self.target = ChatTarget::None;
                self.overflow = None;
                return None;
            }
            _ => return None,
        };
        let previous = self.overflow;
        let kind = previous.unwrap_or_else(|| {
            if line.trim_start().starts_with('/') {
                LineKind::Command
            } else {
                LineKind::Message
            }
        });
        self.overflow = more.then_some(kind);
        if !more {
            self.target = ChatTarget::None;
        }
        match kind {
            LineKind::Message => Some(SkirmishPost::Message(line)),
            LineKind::Command if more => None,
            LineKind::Command if previous.is_some() => Some(SkirmishPost::CommandTooLong),
            LineKind::Command => Some(SkirmishPost::Command(line)),
        }
    }

    /// Consume one edit event for drop-in live spectator open chat.
    fn watcher_post(&mut self, result: EditInput) -> Option<WatcherPost> {
        match result {
            EditInput::Sent(line) => {
                let whole_line = self.overflow.is_none();
                self.target = ChatTarget::None;
                self.overflow = None;
                if let Some(muted) = watcher_mute_command(&line).filter(|_| whole_line) {
                    return Some(WatcherPost::SetMuted(muted));
                }
                let trimmed = line.trim();
                (!trimmed.is_empty()).then(|| WatcherPost::Message(trimmed.to_owned()))
            }
            EditInput::Overflowed(chunk) => {
                self.overflow = Some(LineKind::Message);
                let trimmed = chunk.trim();
                (!trimmed.is_empty()).then(|| WatcherPost::Message(trimmed.to_owned()))
            }
            EditInput::Ended => {
                self.target = ChatTarget::None;
                self.overflow = None;
                None
            }
            _ => None,
        }
    }

    pub fn watchers_muted(&self) -> bool {
        self.mute_watchers
    }

    pub fn set_watchers_muted(&mut self, muted: bool) {
        self.mute_watchers = muted;
    }

    pub fn listens(&self, house_index: usize) -> bool {
        // VERA extends the native eight-byte mask to actual House indices,
        // including player Houses after Neutral/Special in a large roster.
        !self.muted.contains(&house_index)
    }

    /// A chat box click: the byte takes the box's new check state
    /// (`HIWORD(wParam) == 1`, `0x00658294..0x006582C3`).
    pub fn set_listens(&mut self, house_index: usize, listens: bool) {
        if listens {
            self.muted.remove(&house_index);
        } else {
            self.muted.insert(house_index);
        }
    }

    /// MPlayer_Defeated's local branch (`0x004FC23E`) sets every byte.
    pub fn local_player_defeated(&mut self) {
        self.muted.clear();
    }
}

/// KeyToASCII `0x0054F450` for the three keys that open the edit: Enter
/// `0x0D`, Backspace or Home `8` and `\` or End `0x5C`. Home and End map
/// before any modifier is read; for the others ToAscii gives a control
/// character with Ctrl held, unless Alt is held too (AltGr).
fn start_target(logical: &Key, ctrl: bool, alt: bool) -> Option<ChatTarget> {
    match logical {
        Key::Named(NamedKey::Home) => Some(ChatTarget::Allies),
        Key::Named(NamedKey::End) => Some(ChatTarget::All),
        _ if ctrl && !alt => None,
        Key::Named(NamedKey::Enter) => Some(ChatTarget::Listeners),
        Key::Named(NamedKey::Backspace) => Some(ChatTarget::Allies),
        Key::Character(text) if text.as_str() == "\\" => Some(ChatTarget::All),
        _ => None,
    }
}

/// The plain chat keys in Skirmish. Modified keys remain available to hotkey bindings.
fn opens_skirmish_chat(key: &Key, modifiers: ModifiersState) -> bool {
    modifiers.is_empty() && matches!(key, Key::Named(NamedKey::Enter | NamedKey::Backspace))
}

/// Keys that open live drop-in spectator open chat (Enter, End, or `\`).
/// Rejects Alt+Enter / Ctrl+Enter so window chords (e.g. fullscreen) never
/// open chat, while keeping AltGr (Ctrl+Alt) working for `\` on European
/// layouts.
fn opens_watcher_chat(logical: &Key, ctrl: bool, alt: bool) -> bool {
    match logical {
        Key::Named(NamedKey::End | NamedKey::Enter) => !ctrl && !alt,
        Key::Character(text) if text.as_str() == "\\" => !(ctrl && !alt),
        _ => false,
    }
}

/// Handle one in-game key edge for a drop-in live spectator's open chat.
/// Returns `true` when the key opened chat or was consumed by an open chat edit.
pub fn watcher_key_edge(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    modifiers: ModifiersState,
    watcher_name: Option<&str>,
    edge: &InGameKeyEdge<'_>,
    effects: &mut ChatEffects,
) -> bool {
    let list = ctx.messages.list();
    if !list.editing() {
        if !edge.state.is_pressed()
            || edge.repeat
            || modifiers.super_key()
            || !opens_watcher_chat(edge.logical, modifiers.control_key(), modifiers.alt_key())
        {
            return false;
        }
        let _ = open_watcher_edit(ctx, strings, watcher_name);
        return true;
    }
    if !edge.state.is_pressed() {
        return true;
    }
    for key in edit_keys(edge) {
        let font = ctx.bit_font;
        let result = ctx
            .messages
            .list_mut()
            .input(key, &|text| font.text_width(text) as i32);
        watcher_input(ctx, strings, key, result, effects);
    }
    true
}

/// The keys one press feeds Input `0x005D4510`. The window procedure drops
/// key-down repeats (`0x0054F81D`, lParam bit 30) but not WM_CHAR repeats,
/// so held Backspace and held characters repeat while Enter, Escape, Home
/// and End do not. The keyboard map `0x0054F530` turns Home into a delete
/// and End into `\`; a raw VK_BACK deletes nothing, its WM_CHAR does.
fn edit_keys(edge: &InGameKeyEdge<'_>) -> Vec<EditKey> {
    let once = |key| if edge.repeat { Vec::new() } else { vec![key] };
    match edge.logical {
        Key::Named(NamedKey::Enter) => once(EditKey::Enter),
        Key::Named(NamedKey::Escape) => once(EditKey::Escape),
        Key::Named(NamedKey::Home) => once(EditKey::Delete),
        Key::Named(NamedKey::End) => once(EditKey::Unit(u16::from(b'\\'))),
        Key::Named(NamedKey::Backspace) => vec![EditKey::Delete],
        _ => edge
            .text
            .map(|text| text.encode_utf16().map(EditKey::Unit).collect())
            .unwrap_or_else(|| vec![EditKey::Other]),
    }
}

/// The pre-hook for one in-game key edge. True when the key is consumed:
/// it opened the edit, or an edit is open (Input zeroes every key's slot).
pub fn key_edge(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    modifiers: ModifiersState,
    skirmish_available: bool,
    spawn_cancel_available: bool,
    skirmish_cheats_enabled: bool,
    skirmish_spawn_armed: bool,
    edge: &InGameKeyEdge<'_>,
    effects: &mut ChatEffects,
) -> bool {
    // VERA's chat box: Escape closes only the menu open on a player's name.
    if edge.state.is_pressed()
        && edge.logical == &Key::Named(NamedKey::Escape)
        && ctx.messages.chat_box_mut().close_menu(ctx.now_ms).is_some()
    {
        return true;
    }
    let list = ctx.messages.list();
    if !list.editing() {
        if !edge.state.is_pressed() || edge.repeat {
            return false;
        }
        if !session_mode.is_network() {
            if edge.logical == &Key::Named(NamedKey::Escape)
                && spawn_cancel_available
                && skirmish_spawn_armed
            {
                effects.cancel_skirmish_spawn = true;
                return true;
            }
            if opens_skirmish_chat(edge.logical, modifiers) && skirmish_available {
                return open_edit(ctx, session, strings, ChatTarget::Skirmish, effects);
            }
            if edge.text == Some("/")
                && !modifiers.super_key()
                && skirmish_cheats_enabled
                && skirmish_available
            {
                let (list, chat) = ctx.messages.list_and_chat_mut();
                if list.add_edit("", [1.0; 3], true) {
                    chat.begin_line(ChatTarget::Skirmish);
                    effects.cancel_skirmish_spawn = true;
                    apply_input(
                        ctx,
                        session,
                        beacons,
                        ime,
                        strings,
                        session_mode,
                        EditKey::Unit(u16::from(b'/')),
                        effects,
                    );
                    return true;
                }
            }
            return false;
        }
        let Some(target) = start_target(edge.logical, modifiers.control_key(), modifiers.alt_key())
        else {
            return false;
        };
        // 0x0055E4E2: PlayerPtr's selected beacon picks the branch.
        if beacons::own_selected(beacons, ctx.sim_runtime) {
            return open_beacon_edit(ctx, session, beacons, strings, session_mode, effects);
        }
        if ctx.messages.chat_box_on() {
            return open_box(ctx, session, strings, box_tab(target), effects);
        }
        return open_edit(ctx, session, strings, target, effects);
    }
    if !edge.state.is_pressed() {
        return true;
    }
    // VERA's chat box: Tab moves the line to the next tab that takes text.
    if ctx.messages.chat_box_on()
        && ctx.messages.chat().target == ChatTarget::Box
        && edge.logical == &Key::Named(NamedKey::Tab)
    {
        let next = match ctx.messages.chat_box().tab() {
            ChatTab::All => ChatTab::Allied,
            ChatTab::Allied => ChatTab::Pm,
            ChatTab::System | ChatTab::Pm => ChatTab::All,
        };
        ctx.messages.chat_box_mut().select_tab(next);
        return true;
    }
    // Page Up and Page Down scroll its history while a line is typed.
    if ctx.messages.box_owns_edit()
        && let Key::Named(page @ (NamedKey::PageUp | NamedKey::PageDown)) = edge.logical
    {
        let older = *page == NamedKey::PageUp;
        ctx.messages.chat_box_mut().page(older);
        return true;
    }
    for key in edit_keys(edge) {
        apply_input(
            ctx,
            session,
            beacons,
            ime,
            strings,
            session_mode,
            key,
            effects,
        );
    }
    true
}

/// The pre-hook's head (`0x0055E42C..0x0055E465`): every unit queued from
/// WM_IME_CHAR at `0xB730EC` goes to Input before the frame's key.
pub fn commit_text(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    text: &str,
    effects: &mut ChatEffects,
) {
    if !ctx.messages.editing() {
        return;
    }
    // An input-method commit can be followed by more composition,
    // keyboard editing or cancellation. Only submission delivers it.
    if session_mode.is_network()
        && !text.is_empty()
        && matches!(
            ctx.messages.chat().target,
            ChatTarget::All | ChatTarget::Listeners | ChatTarget::Allies
        )
    {
        ctx.messages.list_mut().defer_overflow();
    }
    for unit in text.encode_utf16() {
        apply_input(
            ctx,
            session,
            beacons,
            ime,
            strings,
            session_mode,
            EditKey::Unit(unit),
            effects,
        );
    }
    // VERA: the label shows the committed text now (see the module notes).
    if !matches!(
        ctx.messages.chat().target,
        ChatTarget::Skirmish | ChatTarget::Watcher | ChatTarget::Box
    ) && beacons::own_selected(beacons, ctx.sim_runtime)
    {
        follow_label(
            ime,
            ctx.messages,
            beacons,
            ctx.sim_runtime,
            session,
            session_mode,
            None,
            &mut effects.radar_events,
        );
    }
}

/// The pre-hook's composition test `[0x00B7356C]` (`0x0055E671`): while an
/// input-method composition is open, the selected beacon's label follows
/// the line and the composition.
pub fn composition_changed(
    ime: &ImeState,
    messages: &mut MatchMessagesState,
    beacons: &mut BeaconManager,
    sim_runtime: &SimHost,
    session: &mut MatchSession,
    session_mode: SessionMode,
    radar_events: &mut Vec<(u16, u16)>,
) {
    if !matches!(
        messages.chat().target,
        ChatTarget::Skirmish | ChatTarget::Watcher | ChatTarget::Box
    ) && messages.editing()
        && ime.composition(ImeTarget::InGameChat).is_some()
    {
        follow_label(
            ime,
            messages,
            beacons,
            sim_runtime,
            session,
            session_mode,
            None,
            radar_events,
        );
    }
}

/// The open composition `0x00B73318` the label appends.
fn composition(ime: &ImeState) -> Option<Vec<u16>> {
    ime.composition(ImeTarget::InGameChat)
        .map(|(units, _)| units.to_vec())
}

/// `0x0055E6B3..0x0055E734`: GetEditBuffer, then the composition and `_`,
/// written into the first selected beacon without sending it. `typed`
/// stands in for the list's buffer once Input has ended the edit.
fn follow_label(
    ime: &ImeState,
    messages: &mut MatchMessagesState,
    beacons: &mut BeaconManager,
    sim_runtime: &SimHost,
    session: &mut MatchSession,
    session_mode: SessionMode,
    typed: Option<Vec<u16>>,
    radar_events: &mut Vec<(u16, u16)>,
) {
    // Visible online chat can contain a private command. On LAN keep
    // composition off the beacon even before the first commit.
    if messages.chat().target.online_chat(session_mode)
        || messages.list().has_composed_draft()
        || (messages.chat().target != ChatTarget::None
            && ime.composition(ImeTarget::InGameChat).is_some())
    {
        return;
    }
    let mut text = typed
        .or_else(|| {
            let list = messages.list();
            list.edit_typed().map(<[u16]>::to_vec)
        })
        .unwrap_or_default();
    text.extend(composition(ime).unwrap_or_default());
    text.push(u16::from(b'_'));
    edit_beacon_and_apply(
        beacons,
        sim_runtime,
        session,
        session_mode,
        Some(&text),
        BeaconTarget::Selected,
        false,
        radar_events,
    );
}

fn edit_beacon_and_apply(
    beacons: &mut BeaconManager,
    sim_runtime: &SimHost,
    session: &mut MatchSession,
    session_mode: SessionMode,
    text: Option<&[u16]>,
    target: BeaconTarget,
    broadcast: bool,
    radar_events: &mut Vec<(u16, u16)>,
) {
    let effects = beacons::edit_beacon_message(
        beacons,
        sim_runtime,
        session,
        session_mode,
        text,
        target,
        broadcast,
    );
    if let Some(((rx, ry), _)) = effects.radar_event {
        radar_events.push((rx, ry));
    }
}

/// A right press or release (key 2 or `0x802`) ends an open edit; the game
/// still handles the click.
pub fn right_button(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    effects: &mut ChatEffects,
) {
    // Android: the long press that opened this edit also carries the mapper's
    // right click, which would end it at once.
    #[cfg(target_os = "android")]
    if ctx.messages.touch_opened_recently() {
        return;
    }
    if ctx.messages.editing() {
        apply_input(
            ctx,
            session,
            beacons,
            ime,
            strings,
            session_mode,
            EditKey::RightClick,
            effects,
        );
    }
}

/// Open the in-game chat edit in watcher mode (observer prefix and color,
/// routing submission into `ChatEffects::watcher_chats`). Overflow is disabled
/// so each watcher chat submission stays within one editable line (`<= 97`
/// UTF-16 units) and maps 1:1 to a single `watch_chat` cooldown window.
fn open_watcher_edit(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    watcher_name: Option<&str>,
) -> bool {
    let fallback = strings.label("GUI:Observer", "Observer");
    let name = watcher_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&fallback);
    let template = strings.text("TXT_FROM");
    let prefix = crate::assets::csf_file::format_csf(
        &template,
        &[crate::assets::csf_file::CsfArg::Str(name)],
    );
    let rgb = crate::app::input::messages::observer_chat_rgb(ctx.rules);
    let (list, chat) = ctx.messages.list_and_chat_mut();
    if list.add_edit(&prefix, rgb, false) {
        chat.begin_line(ChatTarget::Watcher);
        true
    } else {
        false
    }
}

/// Target for touch-initiated chat (`open_touch_edit` / `send_line`):
/// refused during replay playback, routed to `ChatTarget::Watcher` for live
/// watchers, and matching keyboard Enter (`Skirmish` or `Listeners`) otherwise.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn touch_chat_target(watching: bool, replay: bool, skirmish_available: bool) -> Option<ChatTarget> {
    if replay {
        None
    } else if watching {
        Some(ChatTarget::Watcher)
    } else if skirmish_available {
        Some(ChatTarget::Skirmish)
    } else {
        Some(ChatTarget::Listeners)
    }
}

/// Android: the message lane's long press opens the chat as Enter does:
/// refused in replays, `ChatTarget::Watcher` when watching a live match, the
/// Skirmish target in an offline skirmish (which also cancels a pending spawn
/// order), and listeners otherwise. The browser's touch HUD opens it the same
/// way for the line it sends ([`send_line`]). Returns whether the edit opened.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub fn open_touch_edit(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    strings: &Strings,
    watching: bool,
    watcher_name: Option<&str>,
    skirmish_available: bool,
    effects: &mut ChatEffects,
) -> bool {
    if ctx.messages.editing() {
        return false;
    }
    let Some(target) = touch_chat_target(watching, ctx.replay_playback, skirmish_available) else {
        return false;
    };
    let opened = if target == ChatTarget::Watcher {
        open_watcher_edit(ctx, strings, watcher_name)
    } else {
        open_edit(ctx, session, strings, target, effects)
    };
    #[cfg(target_os = "android")]
    if opened {
        ctx.messages.mark_touch_opened();
    }
    opened
}

/// The browser touch HUD's chat: a whole line from the page's own text box
/// (the phone's keyboard and input methods are the page's), sent as Enter
/// sends the edit.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[allow(clippy::too_many_arguments)]
pub fn send_line(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    watching: bool,
    watcher_name: Option<&str>,
    skirmish_available: bool,
    text: &str,
    effects: &mut ChatEffects,
) {
    if ctx.replay_playback {
        return;
    }
    let editing = ctx.messages.editing();
    // The touch HUD submits a separate line. Check it before touching
    // the selected beacon or appending to a pending keyboard draft.
    let target = if editing {
        Some(ctx.messages.chat().target)
    } else {
        touch_chat_target(watching, ctx.replay_playback, skirmish_available)
    };
    let online = target.is_some_and(|target| target.online_chat(session_mode));
    // VERA's chat box takes a player's line, unless it is a selected beacon's
    // label.
    let boxed = if editing {
        ctx.messages.box_owns_edit()
    } else {
        ctx.messages.chat_box_on()
            && session_mode.is_network()
            && target == Some(ChatTarget::Listeners)
            && (online || !beacons::own_selected(beacons, ctx.sim_runtime))
    };
    if boxed && !text.trim().is_empty() {
        box_line(ctx, session, session_mode, strings, text, effects);
        return;
    }
    if online && lobby_command(strings, text, false) {
        lobby_notice(ctx);
        return;
    }
    if text.trim().is_empty()
        || (!editing
            && !open_touch_edit(
                ctx,
                session,
                strings,
                watching,
                watcher_name,
                skirmish_available,
                effects,
            ))
    {
        return;
    }
    commit_text(
        ctx,
        session,
        beacons,
        ime,
        strings,
        session_mode,
        text,
        effects,
    );
    apply_input(
        ctx,
        session,
        beacons,
        ime,
        strings,
        session_mode,
        EditKey::Enter,
        effects,
    );
}

/// Android/Horizon: one Backspace in the open chat edit.
#[cfg(any(target_os = "android", target_os = "horizon"))]
pub fn backspace(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    effects: &mut ChatEffects,
) {
    if ctx.messages.editing() {
        apply_input(
            ctx,
            session,
            beacons,
            ime,
            strings,
            session_mode,
            EditKey::Delete,
            effects,
        );
    }
}

/// Android: a tap on the message lane while the edit is open sends it, as
/// Enter does; returns whether it did.
#[cfg(target_os = "android")]
pub fn send_touch(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    effects: &mut ChatEffects,
) -> bool {
    if !ctx.messages.editing() {
        return false;
    }
    apply_input(
        ctx,
        session,
        beacons,
        ime,
        strings,
        session_mode,
        EditKey::Enter,
        effects,
    );
    true
}

/// The chat branch `0x0055E519..0x0055E5B4`: the prefix is `TXT_FROM` with
/// the player's House UI name, in the player's colour; overflow is on and
/// no sound plays. The cursor character 0 draws no caret.
fn open_edit(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    strings: &Strings,
    target: ChatTarget,
    effects: &mut ChatEffects,
) -> bool {
    let Some(local) = local_house(ctx.sim_runtime) else {
        return false;
    };
    // VERA shared control: a shared House's player writes under its own name.
    let Some(name) = crate::app::match_runtime::network_match::local_source(session)
        .and_then(|source| {
            crate::app::match_runtime::network_match::shared_house_player_name(session, source)
        })
        .or_else(|| {
            crate::app::match_protocol::house_ui::house_ui_name(
                ctx.sim_runtime,
                ctx.rules,
                strings,
                local,
            )
        })
    else {
        return false;
    };
    let template = strings.text("TXT_FROM");
    let prefix = crate::assets::csf_file::format_csf(
        &template,
        &[crate::assets::csf_file::CsfArg::Str(&name)],
    );
    let rgb = crate::app::input::messages::player_line_rgb(
        ctx.sim_runtime,
        ctx.house_colors,
        ctx.rules,
        local,
    );
    // The chat box gets a touch screen's line whole (`apply_input`): no part
    // of it may go out ahead, to everyone.
    let splits = target == ChatTarget::Skirmish || !ctx.messages.chat_box_on();
    let (list, chat) = ctx.messages.list_and_chat_mut();
    if list.add_edit(&prefix, rgb, splits) {
        chat.begin_line(target);
        if target == ChatTarget::Skirmish {
            effects.cancel_skirmish_spawn = true;
        }
    }
    true
}

/// Start a hidden edit in the player’s color without a chat audience.
/// The selected beacon starts with an empty label and a cursor.
fn open_beacon_edit(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    strings: &Strings,
    session_mode: SessionMode,
    effects: &mut ChatEffects,
) -> bool {
    let Some(local) = local_house(ctx.sim_runtime) else {
        return false;
    };
    let prefix = strings.text("TXT_BEACON_MESSAGE");
    let rgb = crate::app::input::messages::player_line_rgb(
        ctx.sim_runtime,
        ctx.house_colors,
        ctx.rules,
        local,
    );
    let (list, chat) = ctx.messages.list_and_chat_mut();
    if list.add_edit(&prefix, rgb, false) {
        list.hide_edit();
        chat.begin_line(ChatTarget::None);
    }
    let cursor = [u16::from(b'_')];
    edit_beacon_and_apply(
        beacons,
        ctx.sim_runtime,
        session,
        session_mode,
        Some(&cursor),
        BeaconTarget::Selected,
        false,
        &mut effects.radar_events,
    );
    true
}

fn apply_input(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    beacons: &mut BeaconManager,
    ime: &ImeState,
    strings: &Strings,
    session_mode: SessionMode,
    key: EditKey,
    effects: &mut ChatEffects,
) {
    // GetEditBuffer 0x005D4400 reads the list's own buffer, which keeps the
    // last text after Input ends the edit.
    let font = ctx.bit_font;
    let box_on = ctx.messages.chat_box_on();
    let (list, chat) = ctx.messages.list_and_chat_mut();
    let draft = list.has_composed_draft();
    let before = if !draft && key == EditKey::RightClick {
        list.edit_typed().unwrap_or_default().to_vec()
    } else {
        Vec::new()
    };
    // The box (including its touch editor) parses commands after editing.
    // Dropping a pasted separator could turn a whisper into public text.
    let box_input_line = chat.target == ChatTarget::Box
        || (box_on && chat.target == ChatTarget::Listeners && session_mode.is_network());
    let key = if (box_input_line || (draft && chat.target.online_chat(session_mode)))
        && matches!(key, EditKey::Unit(9..=13))
    {
        EditKey::Unit(u16::from(b' '))
    } else {
        key
    };
    if key == EditKey::Enter
        && chat.target.online_chat(session_mode)
        && chat.overflow != Some(LineKind::Command)
        && list
            .draft_continuations()
            .any(|tail| lobby_command(strings, &String::from_utf16_lossy(tail), false))
    {
        chat.overflow = Some(LineKind::Command);
    }
    let mut result = list.input(key, &|text| font.text_width(text) as i32);
    if chat.target == ChatTarget::Box {
        box_input(ctx, session, session_mode, strings, result, effects);
        return;
    }
    if chat.target == ChatTarget::Watcher {
        watcher_input(ctx, strings, key, result, effects);
        return;
    }
    if chat.target == ChatTarget::Skirmish {
        match chat.skirmish_post(result) {
            Some(SkirmishPost::Message(text)) => {
                if let Some(local) = local_house(ctx.sim_runtime)
                    && let Some(name) = crate::app::match_protocol::house_ui::house_ui_name(
                        ctx.sim_runtime,
                        ctx.rules,
                        strings,
                        local,
                    )
                {
                    let rgb = crate::app::input::messages::player_line_rgb(
                        ctx.sim_runtime,
                        ctx.house_colors,
                        ctx.rules,
                        local,
                    );
                    crate::app::input::messages::post_chat_line(
                        ctx,
                        &mut effects.sounds,
                        &name,
                        &text,
                        rgb,
                    );
                }
            }
            Some(SkirmishPost::Command(line)) => {
                effects.skirmish_commands.push(line);
            }
            Some(SkirmishPost::CommandTooLong) => {
                crate::app::input::messages::post_selection_navigation_text(
                    ctx,
                    &crate::i18n::tr("VERA:CheatTooLong"),
                );
            }
            None => {}
        }
        return;
    }
    let online = chat.target.online_chat(session_mode);
    // VERA's chat box is on, so only a touch screen's long press opened this
    // line: it goes where the box says too.
    if let EditInput::Sent(text) = &result
        && chat.target == ChatTarget::Listeners
        && ctx.messages.chat_box_on()
        && session_mode.is_network()
        && (online || !beacons::own_selected(beacons, ctx.sim_runtime))
    {
        ctx.messages.chat_mut().begin_line(ChatTarget::None);
        box_line(ctx, session, session_mode, strings, text, effects);
        return;
    }
    if online && reserve_lobby_command(ctx, strings, key, &mut result) {
        return;
    }
    // Selecting a marker during a visible online edit must never redirect
    // the text or its cancellation to the marker's public label.
    if !draft && !online {
        let own = beacons::own_selected(beacons, ctx.sim_runtime);
        let typed = match &result {
            EditInput::Sent(text) => text.encode_utf16().collect(),
            _ => ctx
                .messages
                .list()
                .edit_typed()
                .map_or(before, <[u16]>::to_vec),
        };
        // Keep the selected beacon label in sync with the open edit.
        // Escape clears the label and sends that change.
        if (own && result == EditInput::Typed)
            || matches!(
                result,
                EditInput::Deleted | EditInput::Ended | EditInput::Overflowed(_)
            )
            || composition(ime).is_some()
        {
            if key == EditKey::Escape {
                edit_beacon_and_apply(
                    beacons,
                    ctx.sim_runtime,
                    session,
                    session_mode,
                    None,
                    BeaconTarget::Selected,
                    true,
                    &mut effects.radar_events,
                );
            } else {
                follow_label(
                    ime,
                    ctx.messages,
                    beacons,
                    ctx.sim_runtime,
                    session,
                    session_mode,
                    Some(typed.clone()),
                    &mut effects.radar_events,
                );
            }
        }
        // An owned beacon receives the submission as its label.
        if matches!(result, EditInput::Sent(_) | EditInput::Overflowed(_)) && own {
            edit_beacon_and_apply(
                beacons,
                ctx.sim_runtime,
                session,
                session_mode,
                Some(&typed),
                BeaconTarget::Selected,
                true,
                &mut effects.radar_events,
            );
            if matches!(result, EditInput::Sent(_)) {
                ctx.messages.chat_mut().target = ChatTarget::None;
            }
            return;
        }
    }
    match result {
        EditInput::Ended if key == EditKey::Escape => {
            ctx.messages.chat_mut().target = ChatTarget::None;
        }
        EditInput::Sent(text) => {
            let target = ctx.messages.chat().target;
            let whole_line = ctx.messages.chat().overflow.is_none();
            if let Some(muted) = watcher_mute_command(&text).filter(|_| whole_line) {
                apply_watcher_mute(ctx, muted);
                let chat = ctx.messages.chat_mut();
                chat.target = ChatTarget::None;
                chat.overflow = None;
                return;
            }
            // The line goes to its recipients like any other, so a `/pause`
            // or `/resume` line tells them who asked before it asks.
            send(
                ctx,
                session,
                session_mode,
                strings,
                &mut effects.sounds,
                target,
                crate::ui::messages::submitted_lines(&text),
            );
            if let Some(want) = pause_command(&text).filter(|_| whole_line) {
                effects.pause_commands.push(want);
            }
            // 0x0055F1BD: result 3 clears the target.
            ctx.messages.chat_mut().target = ChatTarget::None;
        }
        EditInput::Overflowed(chunk) => {
            ctx.messages.chat_mut().overflow = Some(LineKind::Message);
            let target = ctx.messages.chat().target;
            send(
                ctx,
                session,
                session_mode,
                strings,
                &mut effects.sounds,
                target,
                std::iter::once(chunk.as_str()),
            );
        }
        _ => {}
    }
}

/// The lobby still handles these commands. During a match the pager is
/// unavailable, so neither their arguments nor an automatic continuation
/// may enter the public chat queue.
fn lobby_command(strings: &Strings, line: &str, partial: bool) -> bool {
    let line = line.trim_start();
    let word = line.split_whitespace().next().unwrap_or_default();
    let incomplete = partial && word == line;
    if word.is_empty() {
        return incomplete;
    }
    let word = word.to_lowercase();
    if incomplete && ("/resume".starts_with(&word) || "/pause".starts_with(&word)) {
        return true;
    }
    let matches = |command: &str| {
        let command = command.trim().to_lowercase();
        if incomplete {
            command.starts_with(&word)
        } else {
            command == word
        }
    };
    [
        ("TXT_PAGE_COMMAND", "/page"),
        ("TXT_REPLY_COMMAND", "/reply"),
        ("TXT_REPLY_COMMAND_SHORT", "/r"),
        ("TXT_ONLINE_COMMAND", "/on"),
    ]
    .into_iter()
    .any(|(key, default)| {
        matches(default)
            || strings
                .table()
                .and_then(|table| table.get(key))
                .is_some_and(matches)
    })
}

fn lobby_notice(ctx: &mut MessageCtx<'_>) {
    crate::app::input::messages::post_silent_grey_notice(
        ctx,
        &crate::i18n::tr("VERA:LobbyCommandOnly"),
    );
}

fn watcher_input(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    key: EditKey,
    mut result: EditInput,
    effects: &mut ChatEffects,
) {
    if reserve_lobby_command(ctx, strings, key, &mut result) {
        return;
    }
    match ctx.messages.chat_mut().watcher_post(result) {
        Some(WatcherPost::Message(line)) => effects.watcher_chats.push(line),
        Some(WatcherPost::SetMuted(muted)) => apply_watcher_mute(ctx, muted),
        None => {}
    }
}

/// Inspect each new line before automatic delivery. A very narrow
/// lane can wrap even between the slash and the command. Keep just that
/// undecided prefix until a word boundary or a mismatch.
fn reserve_lobby_command(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    key: EditKey,
    result: &mut EditInput,
) -> bool {
    let (list, chat) = ctx.messages.list_and_chat_mut();
    let blocked = chat.clipped_command || chat.overflow == Some(LineKind::Command);
    match result {
        EditInput::Overflowed(chunk) => {
            if blocked {
                // Part of this command is now outside the editable line.
                chat.overflow = Some(LineKind::Command);
                chat.clipped_command = false;
                return true;
            }
            chunk.insert_str(0, &chat.held_word);
            chat.held_word.clear();
            let tail = list.edit_typed().unwrap_or_default();
            let mut line = chunk.clone();
            line.push_str(&String::from_utf16_lossy(tail));
            if !lobby_command(strings, &line, true) {
                return false;
            }
            if line.trim_start().contains(char::is_whitespace) {
                chat.overflow = Some(LineKind::Command);
            } else {
                chat.held_word.push_str(chunk.trim_start());
            }
            true
        }
        EditInput::Sent(text) => {
            text.insert_str(0, &chat.held_word);
            chat.held_word.clear();
            // Window wrapping and packet boundaries can differ. Check the
            // full draft and every outgoing part before the first send.
            if blocked
                || lobby_command(strings, text, false)
                || crate::ui::messages::submitted_lines(text)
                    .skip(1)
                    .any(|line| lobby_command(strings, line, false))
            {
                chat.begin_line(ChatTarget::None);
                lobby_notice(ctx);
                return true;
            }
            false
        }
        EditInput::Unchanged if !blocked => {
            if let EditKey::Unit(unit) = key
                && (matches!(unit, 9..=13) || (chat.target == ChatTarget::Watcher && unit >= 0x20))
            {
                // Pasted tabs and newlines still separate the word even
                // though the editor drops them. A watcher can lose the
                // slash to clipping but fit a thin letter from the body.
                let mut candidate = chat.held_word.clone();
                candidate.push_str(&String::from_utf16_lossy(
                    list.edit_typed().unwrap_or_default(),
                ));
                candidate
                    .push(char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER));
                if !candidate.trim().is_empty() && lobby_command(strings, &candidate, true) {
                    if chat.held_word.is_empty() {
                        chat.clipped_command = true;
                    } else {
                        chat.overflow = Some(LineKind::Command);
                    }
                }
            }
            false
        }
        EditInput::Deleted if list.edit_typed() == Some(&[]) => {
            chat.held_word.clear();
            chat.clipped_command = false;
            false
        }
        EditInput::Ended => {
            chat.held_word.clear();
            chat.clipped_command = false;
            if blocked && key == EditKey::Enter {
                chat.begin_line(ChatTarget::None);
                lobby_notice(ctx);
                return true;
            }
            chat.overflow = None;
            false
        }
        _ => false,
    }
}

/// VERA: a typed line that is only `/pause` or `/resume`, ASCII
/// case-insensitively, also asks for the shared pause (true) or its end,
/// after it is sent as chat like any other line.
fn pause_command(line: &str) -> Option<bool> {
    let word = line.trim_matches(' ');
    if word.eq_ignore_ascii_case("/pause") {
        Some(true)
    } else if word.eq_ignore_ascii_case("/resume") {
        Some(false)
    } else {
        None
    }
}

/// Local chat command to mute (`Some(true)`) or unmute (`Some(false)`) incoming
/// live spectator chat lines without broadcasting anything to the match.
fn watcher_mute_command(line: &str) -> Option<bool> {
    let trimmed = line.trim();
    if trimmed.eq_ignore_ascii_case("/mutewatchers") {
        return Some(true);
    }
    if trimmed.eq_ignore_ascii_case("/unmutewatchers") {
        return Some(false);
    }
    let mut words = trimmed.split_ascii_whitespace();
    let cmd = words.next()?;
    let arg = words.next()?;
    if words.next().is_some() || !arg.eq_ignore_ascii_case("watchers") {
        return None;
    }
    if cmd.eq_ignore_ascii_case("/mute") {
        Some(true)
    } else if cmd.eq_ignore_ascii_case("/unmute") {
        Some(false)
    } else {
        None
    }
}

fn apply_watcher_mute(ctx: &mut MessageCtx<'_>, muted: bool) {
    ctx.messages.chat_mut().set_watchers_muted(muted);
    let key = if muted {
        "VERA:WatcherChatMuted"
    } else {
        "VERA:WatcherChatUnmuted"
    };
    crate::app::input::messages::post_silent_grey_notice(ctx, &crate::i18n::tr(key));
}

/// VERA: a line this game sends to everyone by itself, sent and echoed like
/// a typed one: the caught-up line (`network_match::post_caught_up`).
pub fn send_to_all(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    text: &str,
) {
    send(
        ctx,
        session,
        session_mode,
        strings,
        sounds,
        ChatTarget::All,
        std::iter::once(text),
    );
}

/// The send block `0x0055EDBF..0x0055F110` for results 3 and 4.
fn send<'a>(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    target: ChatTarget,
    lines: impl Iterator<Item = &'a str>,
) {
    if !session_mode.is_network() {
        return;
    }
    let Some(local) = local_house(ctx.sim_runtime) else {
        return;
    };
    let Some((mut recipients, mut refused)) =
        route(session, ctx.sim_runtime, ctx.messages.chat(), local, target)
    else {
        return;
    };
    if target == ChatTarget::Listeners && ctx.messages.chat_box_on() {
        // The Diplomacy tick covers a whole House. Players sharing it can
        // be muted individually, and observers cannot send to a subset.
        let count = recipients.len();
        recipients.retain(|&source| {
            let name = crate::app::match_runtime::network_match::participant_name(session, source);
            !ctx.messages.chat_box().is_muted(&name)
        });
        if recipients.len() != count
            && ctx
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.local_player_defeated())
        {
            refused = true;
        }
    }
    if refused {
        crate::app::input::messages::post_observer_refusal(ctx, strings, sounds);
        // Refusing an automatic line must keep the rest of an online
        // edit subject to the same audience and command checks.
        if !target.online_chat(session_mode) || !ctx.messages.editing() {
            ctx.messages.chat_mut().target = ChatTarget::None;
        }
    }
    // 0x0055F0A8..0x0055F104: the local echo under the node name, sent or not.
    let name = crate::app::match_runtime::network_match::local_source(session)
        .map(|source| crate::app::match_runtime::network_match::participant_name(session, source))
        .unwrap_or_default();
    let rgb = crate::app::input::messages::player_line_rgb(
        ctx.sim_runtime,
        ctx.house_colors,
        ctx.rules,
        local,
    );
    let (scope, kind) = match target {
        ChatTarget::Allies => (
            crate::net::lan_messages::ingame::ChatScope::Allied,
            ChatLineKind::Allied,
        ),
        _ => (
            crate::net::lan_messages::ingame::ChatScope::All,
            ChatLineKind::Public,
        ),
    };
    let mut lines = lines.peekable();
    while let Some(text) = lines.next() {
        if !refused && !recipients.is_empty() {
            let audience = if lines.peek().is_some() {
                recipients.clone()
            } else {
                std::mem::take(&mut recipients)
            };
            session.request_chat(audience, text.to_owned(), scope);
        }
        crate::app::input::messages::post_chat_line_kind(
            ctx,
            sounds,
            &name,
            text,
            rgb,
            kind.clone(),
        );
    }
}

/// The observer gate `0x0055EE60..0x0055EF32` and the recipients
/// `0x0055EF38..0x0055F04E`. Returns the participants that get the packet
/// and whether the gate refused the line: once the local player is out
/// (Session+0x300), a Listeners or Allies line with any Multiplay House
/// outside it is not sent. Each Multiplay House inside the target gets the
/// packet on the connection whose name equals its UI name; VERA's
/// participant-to-House map stands in for that match. AI Houses and the
/// local House have no connection.
fn route(
    session: &crate::app::match_runtime::session::MatchSession,
    sim_runtime: &SimHost,
    chat: &ChatState,
    local: InternedId,
    target: ChatTarget,
) -> Option<(Vec<usize>, bool)> {
    let runtime = sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let connected = session.network_connected_source_indices();
    let local_source = crate::app::match_runtime::network_match::local_source(session);
    let houses: Vec<ChatHouse> = sim
        .houses()
        .order()
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, house)| {
            sim.houses()
                .get(house)
                .and_then(|state| state.country())
                .is_some_and(|country| rules.country_multiplay(sim.interner().resolve(country)))
        })
        .map(|(index, house)| ChatHouse {
            index,
            allied: crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(sim.house_alliances()),
                sim.interner(),
                local,
                house,
            ),
            peers: session
                .network_owner_sources(sim.interner().resolve(house))
                .into_iter()
                .filter(|source| connected.contains(source) && Some(*source) != local_source)
                .collect(),
        })
        .collect();
    Some(route_houses(
        target,
        sim.local_player_defeated(),
        chat,
        &houses,
    ))
}

/// The taunt recipients (`0x0053645A..0x0053652B`): the connected peers of
/// the Multiplay Houses whose chat-mask byte is set. The taunt command has
/// already refused a local player who is out, so the observer gate never
/// refuses here.
pub fn listener_peers(
    session: &crate::app::match_runtime::session::MatchSession,
    sim_runtime: &SimHost,
    chat: &ChatState,
    local: InternedId,
) -> Vec<usize> {
    route(session, sim_runtime, chat, local, ChatTarget::Listeners)
        .map_or_else(Vec::new, |(recipients, _)| recipients)
}

/// VERA: the other players of the House at `index`, by the names their chat
/// comes under. The House's own name is cut to 20 letters, and players may
/// share a House.
fn house_players(session: &MatchSession, sim_runtime: &SimHost, index: usize) -> Vec<String> {
    use crate::app::match_runtime::network_match::{local_source, participant_name};
    let Some(runtime) = sim_runtime.runtime() else {
        return Vec::new();
    };
    let sim = &runtime.simulation;
    let Some(house) = sim.houses().order().get(index) else {
        return Vec::new();
    };
    let local = local_source(session);
    session
        .network_owner_sources(sim.interner().resolve(*house))
        .into_iter()
        .filter(|source| Some(*source) != local)
        .map(|source| participant_name(session, source))
        .collect()
}

/// VERA: whether the chat box is on and has muted every player of the House
/// at `index`, whose Diplomacy Chat box then shows unticked.
pub fn house_muted(
    messages: &MatchMessagesState,
    session: &MatchSession,
    sim_runtime: &SimHost,
    index: usize,
) -> bool {
    if !messages.chat_box_on() {
        return false;
    }
    let players = house_players(session, sim_runtime, index);
    !players.is_empty() && players.iter().all(|name| messages.chat_box().is_muted(name))
}

/// A Diplomacy Chat box click (`0x00658294..0x006582C3`). VERA: with the
/// chat box on, an unticked player is muted there too.
pub fn set_house_chat(
    messages: &mut MatchMessagesState,
    session: &MatchSession,
    sim_runtime: &SimHost,
    index: usize,
    on: bool,
) {
    messages.chat_mut().set_listens(index, on);
    if messages.chat_box_on() {
        for name in house_players(session, sim_runtime, index) {
            messages.chat_box_mut().set_muted(&name, !on);
        }
    }
}

/// VERA: the chat box muted `name` or lets them be heard: their House's
/// Diplomacy Chat box follows, unticked once all its players are muted.
fn tick_by_mutes(
    messages: &mut MatchMessagesState,
    session: &MatchSession,
    sim_runtime: &SimHost,
    name: &str,
) {
    let houses = sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.houses().order().len());
    for index in 0..houses {
        let players = house_players(session, sim_runtime, index);
        if players.iter().any(|player| player.eq_ignore_ascii_case(name)) {
            let muted = players.iter().all(|player| messages.chat_box().is_muted(player));
            messages.chat_mut().set_listens(index, !muted);
        }
    }
}

/// One Multiplay House as the send block sees it.
#[derive(Debug, Clone)]
struct ChatHouse {
    /// House array index, the chat mask's index.
    index: usize,
    /// IsAlliedWith(local House, this House).
    allied: bool,
    /// The connected peers whose connections carry this House's name: one,
    /// or each other player sharing it (VERA shared control), so a line to
    /// the local House reaches its teammates.
    peers: Vec<usize>,
}

fn route_houses(
    target: ChatTarget,
    local_inactive: bool,
    chat: &ChatState,
    houses: &[ChatHouse],
) -> (Vec<usize>, bool) {
    let inside = |house: &ChatHouse| match target {
        ChatTarget::None | ChatTarget::Skirmish | ChatTarget::Box | ChatTarget::Watcher => false,
        ChatTarget::Listeners => chat.listens(house.index),
        ChatTarget::Allies => house.allied,
        ChatTarget::All => true,
    };
    if local_inactive
        && matches!(target, ChatTarget::Listeners | ChatTarget::Allies)
        && houses.iter().any(|house| !inside(house))
    {
        return (Vec::new(), true);
    }
    let recipients = houses
        .iter()
        .filter(|house| inside(house))
        .flat_map(|house| house.peers.iter().copied())
        .collect();
    (recipients, false)
}

/// The chat box's kind of a line received with `scope`.
pub fn received_kind(scope: crate::net::lan_messages::ingame::ChatScope) -> ChatLineKind {
    use crate::net::lan_messages::ingame::ChatScope;
    match scope {
        ChatScope::Unknown | ChatScope::All => ChatLineKind::Public,
        ChatScope::Allied => ChatLineKind::Allied,
        ChatScope::Private => ChatLineKind::PmFrom,
    }
}

/// A translation follows the original line's audience, but can arrive
/// after another player's message. Only the original sets the reply target.
pub fn translated_kind(scope: crate::net::lan_messages::ingame::ChatScope) -> ChatLineKind {
    match scope {
        crate::net::lan_messages::ingame::ChatScope::Private => ChatLineKind::PmTranslation,
        _ => received_kind(scope),
    }
}

/// Receive `0x0048D8DD..0x0048D9B8`: the line under the sender's name in its
/// colour, then one more IncomingMessage (`0x0048D995`) on top of
/// Add_Message's own. No mask, alliance or defeat filter applies, but VERA's
/// chat box drops a player it has muted, with no sound and no units. Native
/// takes both from the packet; VERA's caller takes an admitted sender's from
/// the roster ([`chat_sender`](crate::app::match_runtime::network_match::chat_sender)).
/// Returns the UTF-16 units for optional WOL translation.
/// RESIDUAL: the `-MESSAGES` game-name hash filter (`[0xA8D60D]`, off by
/// default) is not ported; the switch is accepted and ignored.
pub fn receive_packet(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    name: &str,
    color: i32,
    text: &str,
    scope: crate::net::lan_messages::ingame::ChatScope,
) -> Vec<u16> {
    if ctx.messages.chat_box_on() && ctx.messages.chat_box().is_muted(name) {
        return Vec::new();
    }
    let rgb = crate::app::input::messages::packet_player_line_rgb(ctx.rules, color);
    let kind = received_kind(scope);
    crate::app::input::messages::post_chat_line_kind(ctx, sounds, name, text, rgb, kind);
    sounds.push(UiSound::IncomingMessage);
    text.encode_utf16().collect()
}

/// VERA's chat box: the tab a chat key opens, by the native key's target.
/// Enter opens the last tab used.
fn box_tab(target: ChatTarget) -> Option<ChatTab> {
    match target {
        ChatTarget::Allies => Some(ChatTab::Allied),
        ChatTarget::All => Some(ChatTab::All),
        _ => None,
    }
}

/// VERA's chat box: opens the full box, focused, with the list's edit as its
/// input. The edit is not drawn in the top-left area and does not split long
/// lines, so each line goes whole to where the box says.
pub fn open_box(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    strings: &Strings,
    tab: Option<ChatTab>,
    effects: &mut ChatEffects,
) -> bool {
    let _ = (strings, effects);
    let Some(local) = local_house(ctx.sim_runtime) else {
        return false;
    };
    let rgb = crate::app::input::messages::player_line_rgb(
        ctx.sim_runtime,
        ctx.house_colors,
        ctx.rules,
        local,
    );
    if ctx.messages.list().editing() && ctx.messages.chat().target != ChatTarget::Box {
        // Another line is being typed (a beacon's label): it keeps the keys.
        return true;
    }
    let chat_box = ctx.messages.chat_box_mut();
    chat_box.open(tab);
    chat_box.set_players(box_player_names(session));
    chat_box.set_own_name(&box_own_name(session));
    let font = ctx.bit_font;
    let (list, chat) = ctx.messages.list_and_chat_mut();
    if list.editing() {
        // Already typing: the box's draft replaces the line, as a click on
        // a name or a tab may have changed it.
        let typed = list.edit_typed().map_or(0, <[u16]>::len);
        for _ in 0..typed {
            list.input(EditKey::Delete, &|text| font.text_width(text) as i32);
        }
    } else if list.add_edit("", rgb, false) {
        chat.begin_line(ChatTarget::Box);
    } else {
        ctx.messages.chat_box_mut().cancel(ctx.now_ms);
        return true;
    }
    let draft = ctx.messages.chat_box().draft().to_owned();
    if !draft.is_empty() {
        retype(ctx, &draft);
    }
    true
}

/// A left click on the chat box (`hit`): a tab shows it, the Chat button
/// pins the box open, the prompt or a name opens the input, a name with a
/// PM to that player, and an entry of a name's menu does what it says. Any
/// click closes the menu.
#[allow(clippy::too_many_arguments)]
pub fn box_pointer(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    strings: &Strings,
    session_mode: SessionMode,
    hit: ChatBoxHit,
    effects: &mut ChatEffects,
) {
    let now_ms = ctx.now_ms;
    let menu = ctx.messages.chat_box_mut().close_menu(now_ms);
    let hit = match (hit, menu) {
        (ChatBoxHit::Menu(NameAction::Mute), Some(name)) => {
            box_mute(ctx, session, &name, &mut effects.sounds);
            return;
        }
        (ChatBoxHit::Menu(NameAction::AddFriend), Some(name)) => {
            effects.add_friends.push(name);
            return;
        }
        (ChatBoxHit::Menu(NameAction::Message), Some(name)) => ChatBoxHit::Name(name),
        (hit, _) => hit,
    };
    if hit == ChatBoxHit::Button {
        ctx.messages.chat_box_mut().toggle_pinned(now_ms);
        return;
    }
    // Outside a network match the box only shows lines: nothing typed in
    // it could be sent.
    if !session_mode.is_network() {
        match hit {
            ChatBoxHit::Tab(tab) => ctx.messages.chat_box_mut().select_tab(tab),
            ChatBoxHit::Input => ctx.messages.chat_box_mut().toggle_pinned(now_ms),
            ChatBoxHit::Button
            | ChatBoxHit::Bar
            | ChatBoxHit::Name(_)
            | ChatBoxHit::Menu(_)
            | ChatBoxHit::Frame => {}
        }
        return;
    }
    match hit {
        ChatBoxHit::Tab(tab) => {
            if ctx.messages.chat_box().focused() {
                open_box(ctx, session, strings, Some(tab), effects);
            } else {
                ctx.messages.chat_box_mut().select_tab(tab);
            }
        }
        ChatBoxHit::Input => {
            open_box(ctx, session, strings, None, effects);
        }
        ChatBoxHit::Name(name) => {
            ctx.messages.chat_box_mut().click_name(&name);
            open_box(ctx, session, strings, None, effects);
        }
        ChatBoxHit::Button | ChatBoxHit::Bar | ChatBoxHit::Menu(_) | ChatBoxHit::Frame => {}
    }
}

/// A right click on the chat box (`hit`) at (x, y): on another player's name
/// it opens their menu, with Add friend if `can_add` says they may join the
/// buddy list, and elsewhere closes the open one.
pub fn box_right_click(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    hit: &ChatBoxHit,
    (x, y): (i32, i32),
    can_add: impl Fn(&str) -> bool,
) {
    let now_ms = ctx.now_ms;
    let chat_box = ctx.messages.chat_box_mut();
    if let ChatBoxHit::Name(name) = hit {
        chat_box.set_own_name(&box_own_name(session));
        let can_add = chat_box.online_buddies() && can_add(name);
        if chat_box.open_menu(name, x, y, can_add) {
            return;
        }
    }
    chat_box.close_menu(now_ms);
}

/// Mutes `name` in the chat box, or lets them be heard again, and says so.
fn box_mute(
    ctx: &mut MessageCtx<'_>,
    session: &MatchSession,
    name: &str,
    sounds: &mut UiSounds,
) {
    let chat_box = ctx.messages.chat_box_mut();
    chat_box.set_own_name(&box_own_name(session));
    match chat_box.toggle_mute(name) {
        Some(muted) => {
            tick_by_mutes(ctx.messages, session, ctx.sim_runtime, name);
            box_mute_notice(ctx, sounds, name, muted);
        }
        None => box_error(ctx, sounds, &ChatBoxError::MuteYourself),
    }
}

/// Says that `name` is muted now, and how to undo it, or no longer.
fn box_mute_notice(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, name: &str, muted: bool) {
    let key = if muted {
        "VERA:ChatBoxMuted"
    } else {
        "VERA:ChatBoxUnmuted"
    };
    let text = crate::i18n::tr(key).replace("{name}", name);
    box_system_line(ctx, sounds, &text);
}

/// Types `text` into the open edit, as if keyed.
fn retype(ctx: &mut MessageCtx<'_>, text: &str) {
    let font = ctx.bit_font;
    let list = ctx.messages.list_mut();
    for unit in text.encode_utf16() {
        list.input(EditKey::Unit(unit), &|text| font.text_width(text) as i32);
    }
}

/// The other connected players, by participant and name.
fn box_players(session: &MatchSession) -> Vec<(usize, String)> {
    let local = crate::app::match_runtime::network_match::local_source(session);
    session
        .network_connected_source_indices()
        .iter()
        .copied()
        .filter(|source| Some(*source) != local)
        .map(|source| {
            (
                source,
                crate::app::match_runtime::network_match::participant_name(session, source),
            )
        })
        .collect()
}

/// The local player's name, which `/w` refuses.
fn box_own_name(session: &MatchSession) -> String {
    crate::app::match_runtime::network_match::local_source(session)
        .map(|source| crate::app::match_runtime::network_match::participant_name(session, source))
        .unwrap_or_default()
}

/// Parse private addresses against the frozen launch roster. A disconnect
/// drops a source from the live set, but its name must still match on retry
/// and on touch keyboards that submit a whole line without opening the edit.
pub fn box_player_names(session: &MatchSession) -> Vec<String> {
    let local = crate::app::match_runtime::network_match::local_source(session);
    session
        .network_setup()
        .into_iter()
        .flat_map(|launch| launch.humans.iter().enumerate())
        .filter(|(source, _)| Some(*source) != local)
        .map(|(_, human)| human.name.clone())
        .collect()
}

fn box_input(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    result: EditInput,
    effects: &mut ChatEffects,
) {
    match result {
        EditInput::Ended => {
            let now_ms = ctx.now_ms;
            ctx.messages.chat_box_mut().cancel(now_ms);
            ctx.messages.chat_mut().target = ChatTarget::None;
        }
        EditInput::Sent(text) | EditInput::Overflowed(text) => {
            ctx.messages.chat_mut().target = ChatTarget::None;
            // The edit ends a sent line with a space; a line that comes back
            // after an error must not gain one each time.
            ctx.messages.chat_box_mut().set_draft(text.trim_end());
            if box_submit(ctx, session, session_mode, strings, effects).is_err() {
                // The typed line stays: the edit opens again with it.
                let tab = Some(ctx.messages.chat_box().tab());
                open_box(ctx, session, strings, tab, effects);
            }
        }
        _ => {
            let typed = ctx
                .messages
                .list()
                .edit_typed()
                .map(String::from_utf16_lossy)
                .unwrap_or_default();
            ctx.messages.chat_box_mut().set_draft(typed);
        }
    }
}

/// VERA's chat box: a whole line from a touch screen's own keyboard, sent as
/// one typed in the box is. A bare `/w Name` or a PM whose recipient became
/// unavailable stays visible for editing. Drop other refused lines so they
/// cannot lead the next one.
fn box_line(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    text: &str,
    effects: &mut ChatEffects,
) {
    if ctx.messages.box_owns_edit() {
        ctx.messages.list_mut().input(EditKey::Escape, &|_| 0);
        ctx.messages.chat_mut().target = ChatTarget::None;
    }
    let line = text.replace(char::is_control, " ");
    let chat_box = ctx.messages.chat_box_mut();
    chat_box.set_players(box_player_names(session));
    chat_box.type_line(line.trim());
    let keep = match box_submit(ctx, session, session_mode, strings, effects) {
        Ok(()) => return,
        Err(ChatBoxError::Empty | ChatBoxError::AmbiguousPlayer(_)) => true,
        Err(ChatBoxError::UnknownPlayer(name)) => {
            ctx.messages.chat_box().label() == ChatDestination::Player(name)
        }
        Err(_) => false,
    };
    if keep {
        let tab = Some(ctx.messages.chat_box().tab());
        open_box(ctx, session, strings, tab, effects);
    } else {
        ctx.messages.chat_box_mut().cancel(ctx.now_ms);
    }
}

/// Sends the chat box's draft where the box says, in as many messages as it
/// takes, or says why it cannot go.
fn box_submit(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    effects: &mut ChatEffects,
) -> Result<(), ChatBoxError> {
    let now_ms = ctx.now_ms;
    let draft = ctx.messages.chat_box().draft().to_owned();
    // The watchers' mute is this game's own command, as on the plain line.
    if let Some(muted) = watcher_mute_command(&draft) {
        ctx.messages.chat_box_mut().cancel(now_ms);
        apply_watcher_mute(ctx, muted);
        return Ok(());
    }
    // A lobby command the box does not carry out itself, such as a page
    // under the string table's own word, is private: it never goes out as
    // chat (the plain line refuses it the same way).
    if ChatTarget::All.online_chat(session_mode)
        && !ctx.messages.chat_box().draft_is_command()
        && lobby_command(strings, &draft, false)
    {
        lobby_notice(ctx);
        return Err(ChatBoxError::LobbyCommand);
    }
    let players = box_players(session);
    let names: Vec<&str> = players.iter().map(|(_, name)| name.as_str()).collect();
    let chat_box = ctx.messages.chat_box_mut();
    chat_box.set_own_name(&box_own_name(session));
    let line = match chat_box.submit(&names, now_ms) {
        Ok(line) => line,
        Err(error) => {
            box_error(ctx, &mut effects.sounds, &error);
            return Err(error);
        }
    };
    if let ChatDestination::Mute { name, on } = &line.to {
        tick_by_mutes(ctx.messages, session, ctx.sim_runtime, name);
        box_mute_notice(ctx, &mut effects.sounds, name, *on);
        return Ok(());
    }
    for text in crate::ui::messages::submitted_lines(&line.text) {
        let sent = send_box(
            ctx,
            session,
            session_mode,
            strings,
            &mut effects.sounds,
            &players,
            &ChatSend {
                to: line.to.clone(),
                text: text.to_owned(),
            },
        );
        if !sent {
            // The line stays to be mended, as after any other error.
            let chat_box = ctx.messages.chat_box_mut();
            if let ChatDestination::Player(name) = &line.to {
                chat_box.click_name(name);
            }
            chat_box.set_draft(draft);
            return Err(ChatBoxError::Refused);
        }
    }
    if line.to == ChatDestination::All
        && let Some(want) = pause_command(&line.text)
    {
        effects.pause_commands.push(want);
    }
    Ok(())
}

/// A chat box line to its recipients, and its echo; false when it was
/// refused, with a notice that says why.
fn send_box(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    players: &[(usize, String)],
    line: &ChatSend,
) -> bool {
    match &line.to {
        // As the native Enter: everyone the Diplomacy screen has ticked.
        ChatDestination::All => send(
            ctx,
            session,
            session_mode,
            strings,
            sounds,
            ChatTarget::Listeners,
            std::iter::once(line.text.as_str()),
        ),
        ChatDestination::Allied => {
            send(
                ctx,
                session,
                session_mode,
                strings,
                sounds,
                ChatTarget::Allies,
                std::iter::once(line.text.as_str()),
            );
        }
        ChatDestination::Player(to) => {
            if !session_mode.is_network() {
                return false;
            }
            let recipients: Vec<usize> = players
                .iter()
                .filter(|(_, name)| name == to)
                .map(|(source, _)| *source)
                .collect();
            // The native observer gate: a player who is out may not whisper
            // to one who still plays.
            if !recipients.is_empty()
                && ctx
                    .sim_runtime
                    .runtime()
                    .is_some_and(|runtime| runtime.simulation.local_player_defeated())
            {
                crate::app::input::messages::post_observer_refusal(ctx, strings, sounds);
                return false;
            }
            // A private line goes to exactly one player: none means they
            // left, two means the name does not say which.
            match recipients.as_slice() {
                [_] => session.request_chat(
                    recipients,
                    line.text.clone(),
                    crate::net::lan_messages::ingame::ChatScope::Private,
                ),
                [] => {
                    box_error(ctx, sounds, &ChatBoxError::UnknownPlayer(to.clone()));
                    return false;
                }
                _ => {
                    box_error(ctx, sounds, &ChatBoxError::AmbiguousPlayer(to.clone()));
                    return false;
                }
            }
            let Some(local) = local_house(ctx.sim_runtime) else {
                return true;
            };
            let name = crate::app::match_runtime::network_match::local_source(session)
                .map(|source| {
                    crate::app::match_runtime::network_match::participant_name(session, source)
                })
                .unwrap_or_default();
            let rgb = crate::app::input::messages::player_line_rgb(
                ctx.sim_runtime,
                ctx.house_colors,
                ctx.rules,
                local,
            );
            crate::app::input::messages::post_chat_line_kind(
                ctx,
                sounds,
                &name,
                &line.text,
                rgb,
                ChatLineKind::PmTo { to: to.clone() },
            );
        }
        ChatDestination::Mute { .. } | ChatDestination::NoPartner | ChatDestination::ReadOnly => {}
    }
    true
}

/// A chat box command's error, as a line on its System tab only.
fn box_error(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, error: &ChatBoxError) {
    let text = match error {
        ChatBoxError::UnknownPlayer(name) => {
            crate::i18n::tr("VERA:ChatBoxUnknownPlayer").replace("{name}", name)
        }
        ChatBoxError::AmbiguousPlayer(name) => {
            crate::i18n::tr("VERA:ChatBoxSameName").replace("{name}", name)
        }
        ChatBoxError::Yourself => crate::i18n::tr("VERA:ChatBoxYourself"),
        ChatBoxError::MissingPlayer => crate::i18n::tr("VERA:ChatBoxMissingPlayer"),
        ChatBoxError::NoReplyTarget => crate::i18n::tr("VERA:ChatBoxNoReply"),
        ChatBoxError::NoPmPartner => crate::i18n::tr("VERA:ChatBoxNoPmPartner"),
        ChatBoxError::MuteNoName => crate::i18n::tr("VERA:ChatBoxMuteNoName"),
        ChatBoxError::MuteYourself => crate::i18n::tr("VERA:ChatBoxMuteYourself"),
        ChatBoxError::NotMuted(name) => {
            crate::i18n::tr("VERA:ChatBoxNotMuted").replace("{name}", name)
        }
        ChatBoxError::ReadOnly => crate::i18n::tr("VERA:ChatBoxReadOnly"),
        // `box_submit` or `send_box` has said why.
        ChatBoxError::Empty | ChatBoxError::LobbyCommand | ChatBoxError::Refused => return,
    };
    box_system_line(ctx, sounds, &text);
}

/// A notice on the chat box's System tab, and in the top-left area as
/// system messages are there.
fn box_system_line(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, text: &str) {
    crate::app::input::messages::post_chat_box_notice(ctx, sounds, text);
}

fn local_house(sim_runtime: &SimHost) -> Option<InternedId> {
    sim_runtime.runtime()?.simulation.session().current_house()
}

#[cfg(all(test, tests_app_input_a_c))]
mod online_tests;

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn three_keys_open_the_edit_and_ctrl_blocks_them() {
        let named = |key| Key::Named(key);
        assert_eq!(
            start_target(&named(NamedKey::Enter), false, false),
            Some(ChatTarget::Listeners)
        );
        assert_eq!(
            start_target(&named(NamedKey::Backspace), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::Home), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::End), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("a".into()), false, false),
            None
        );
        assert_eq!(start_target(&named(NamedKey::Enter), true, false), None);
        assert_eq!(
            start_target(&named(NamedKey::End), true, false),
            Some(ChatTarget::All),
            "Home and End ignore Ctrl"
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), true, true),
            Some(ChatTarget::All),
            "AltGr"
        );
    }

    #[test]
    fn skirmish_chat_opens_on_plain_enter_and_backspace_and_accepts_chat_or_commands() {
        for key in [NamedKey::Enter, NamedKey::Backspace] {
            assert!(opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::empty()
            ));
            assert!(!opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::CONTROL
            ));
        }
        let mut chat = ChatState::default();
        let mut list = crate::ui::messages::MessageList::scenario();
        list.set_width(640);
        for (text, expected) in [
            ("hello", SkirmishPost::Message("hello ".into())),
            ("/help", SkirmishPost::Command("/help ".into())),
        ] {
            chat.target = ChatTarget::Skirmish;
            assert!(list.add_edit("Player: ", [1.0; 3], true));
            for unit in text.encode_utf16() {
                assert_eq!(
                    chat.skirmish_post(list.input(EditKey::Unit(unit), &|s| s.len() as i32)),
                    None
                );
            }
            assert_eq!(
                chat.skirmish_post(list.input(EditKey::Enter, &|s| s.len() as i32)),
                Some(expected)
            );
            assert_eq!(chat.target, ChatTarget::None);
        }
    }

    #[test]
    fn wrapped_skirmish_chat_cannot_turn_into_a_cheat() {
        let mut chat = ChatState::default();
        let message = "Here is the command ";
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed(message.into())),
            Some(SkirmishPost::Message(message.into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::Message("/money 10000".into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed("/spawn ".into())),
            None
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::CommandTooLong)
        );
    }

    #[test]
    fn a_phones_line_goes_where_the_chat_box_says() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 5);
        let sim_runtime = SimHost::without_drivers_for_test();
        let house_colors = crate::map::houses::HouseColorMap::default();
        let mut messages = MatchMessagesState::default();
        messages.turn_chat_box_on();
        messages.chat_box_mut().set_modes(true, true);
        let mut effects = ChatEffects::default();
        let mut ctx = MessageCtx {
            messages: &mut messages,
            bit_font: &font,
            sim_runtime: &sim_runtime,
            rules: None,
            house_colors: &house_colors,
            now_ms: 0,
            lane: crate::app::presentation::sidebar_surface::MessageLaneView {
                x: 0,
                y: 0,
                width: 600,
                typing: false,
            },
            detailed_eva_text: false,
            replay_playback: false,
            campaign_faction_colors: false,
        };
        // With no match running here, Bob is no player in it: his lines are
        // refused, never shown to others.
        for line in ["/w Bob one\ttwo", "/w Bob three", "/w"] {
            send_line(
                &mut ctx,
                &mut MatchSession::default(),
                &mut BeaconManager::default(),
                &ImeState::default(),
                &Strings::new(None),
                SessionMode::Wol,
                false,
                None,
                false,
                line,
                &mut effects,
            );
        }
        assert!(!ctx.messages.editing() && !ctx.messages.chat_box().focused());
        assert_eq!(ctx.messages.chat_box().draft(), "", "nothing waits");

        // A private lobby command the box does not know never goes out as
        // chat, and a full-width space ends a command's word too.
        let strings = Strings::new(None);
        for line in ["/on Bob", "/w\u{3000}Bob secret", "/ON  Bob"] {
            send_line(
                &mut ctx,
                &mut MatchSession::default(),
                &mut BeaconManager::default(),
                &ImeState::default(),
                &strings,
                SessionMode::Wol,
                false,
                None,
                false,
                line,
                &mut effects,
            );
        }
        let all = crate::ui::chat_box::ChatTab::All;
        let shown = ctx.messages.chat_box().lines(all, 50);
        assert!(
            shown.iter().all(|line| !line.text.contains("Bob")),
            "nothing went to the match"
        );
        assert_eq!(ctx.messages.chat_box().draft(), "", "nothing waits");

        // The watchers' mute is carried out here as well.
        for (line, muted) in [("/mutewatchers", true), ("/unmute watchers", false)] {
            send_line(
                &mut ctx,
                &mut MatchSession::default(),
                &mut BeaconManager::default(),
                &ImeState::default(),
                &strings,
                SessionMode::Wol,
                false,
                None,
                false,
                line,
                &mut effects,
            );
            assert_eq!(ctx.messages.chat().watchers_muted(), muted);
            assert!(!ctx.messages.chat_box().is_muted("watchers"));
        }

        // A mute is carried out here, and nothing goes to anyone.
        ctx.messages.chat_box_mut().set_muted("Bob", true);
        assert!(ctx.messages.chat_box().is_muted("Bob"));
        let hear = |ctx: &mut MessageCtx<'_>, name: &str| {
            let mut sounds = UiSounds::default();
            let scope = crate::net::lan_messages::ingame::ChatScope::All;
            let units = receive_packet(ctx, &mut sounds, name, 0, "hi", scope);
            (units.len(), !sounds.as_slice().is_empty())
        };
        assert_eq!(hear(&mut ctx, "bob"), (0, false), "not a sound");
        assert_eq!(hear(&mut ctx, "Ann"), (2, true));

        // Through the menu on the name: a left click elsewhere only closes
        // it, its Mute entry lets them be heard, its PM entry starts one.
        let session = MatchSession::default();
        let bob = ChatBoxHit::Name("Bob".into());
        let mut click = |ctx: &mut MessageCtx<'_>, hit: ChatBoxHit| {
            box_right_click(ctx, &session, &bob, (60, 480), |_| true);
            assert_eq!(ctx.messages.chat_box().menu_name(), Some("Bob"));
            let strings = Strings::new(None);
            box_pointer(ctx, &session, &strings, SessionMode::Wol, hit, &mut effects);
            assert_eq!(ctx.messages.chat_box().menu_name(), None);
        };
        click(&mut ctx, ChatBoxHit::Frame);
        assert!(ctx.messages.chat_box().is_muted("Bob"));
        click(&mut ctx, ChatBoxHit::Menu(NameAction::Mute));
        assert_eq!(hear(&mut ctx, "Bob"), (2, true));
        click(&mut ctx, ChatBoxHit::Menu(NameAction::AddFriend));
        click(&mut ctx, ChatBoxHit::Menu(NameAction::Message));
        assert_eq!(ctx.messages.chat_box().draft(), "/w Bob ");
        box_right_click(&mut ctx, &session, &bob, (60, 480), |_| true);
        box_right_click(&mut ctx, &session, &ChatBoxHit::Frame, (60, 480), |_| true);
        assert_eq!(ctx.messages.chat_box().menu_name(), None);
        assert_eq!(effects.add_friends, ["Bob"]);
    }

    #[test]
    fn only_a_whole_pause_or_resume_line_is_a_command() {
        assert_eq!(pause_command("/pause"), Some(true));
        assert_eq!(pause_command(" /Resume "), Some(false));
        assert_eq!(pause_command("/pause please"), None);
        assert_eq!(pause_command("pause"), None);
    }

    fn houses() -> [ChatHouse; 3] {
        [
            // The local House, an allied peer and an enemy peer.
            ChatHouse {
                index: 0,
                allied: true,
                peers: Vec::new(),
            },
            ChatHouse {
                index: 1,
                allied: true,
                peers: vec![1],
            },
            ChatHouse {
                index: 2,
                allied: false,
                peers: vec![2],
            },
        ]
    }

    #[test]
    fn each_target_picks_its_houses_connections() {
        let mut chat = ChatState::default();
        let houses = houses();
        let route = |target, chat: &ChatState| route_houses(target, false, chat, &houses);
        assert_eq!(route(ChatTarget::Listeners, &chat), (vec![1, 2], false));
        assert_eq!(route(ChatTarget::Allies, &chat), (vec![1], false));
        assert_eq!(route(ChatTarget::All, &chat), (vec![1, 2], false));
        assert_eq!(route(ChatTarget::None, &chat), (vec![], false));
        chat.set_listens(2, false);
        assert_eq!(route(ChatTarget::Listeners, &chat), (vec![1], false));
    }

    #[test]
    fn an_inactive_player_may_only_reach_everyone() {
        let mut chat = ChatState::default();
        let houses = houses();
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![1, 2], false),
            "every House listens"
        );
        assert_eq!(
            route_houses(ChatTarget::Allies, true, &chat, &houses),
            (vec![], true),
            "an enemy is outside"
        );
        chat.set_listens(1, false);
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![], true)
        );
        assert_eq!(
            route_houses(ChatTarget::All, true, &chat, &houses),
            (vec![1, 2], false)
        );
    }

    #[test]
    fn later_house_chat_and_beacons_survive_defeat_and_reset() {
        let mut chat = ChatState::default();
        let houses = [
            ChatHouse {
                index: 8,
                allied: false,
                peers: vec![7],
            },
            ChatHouse {
                index: 31,
                allied: true,
                peers: vec![29],
            },
        ];
        assert_eq!(
            route_houses(ChatTarget::Listeners, false, &chat, &houses),
            (vec![7, 29], false)
        );
        chat.set_listens(31, false);
        assert_eq!(
            route_houses(ChatTarget::Listeners, false, &chat, &houses),
            (vec![7], false)
        );
        chat.local_player_defeated();
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![7, 29], false)
        );
        let mut beacons = crate::app::match_runtime::beacons::BeaconManager::default();
        assert_eq!(beacons.store(31, [10, 20, 0], None), Some(0));
        assert_eq!(
            beacons.iter().next().map(|(house, slot, _)| (house, slot)),
            Some((31, 0))
        );
        beacons = Default::default();
        assert_eq!(beacons.iter().count(), 0);
        assert!(beacons.can_place(31));
    }

    #[test]
    fn the_mask_starts_set_and_defeat_sets_it_again() {
        let mut chat = ChatState::default();
        assert!((0..8).all(|index| chat.listens(index)));
        chat.set_listens(2, false);
        assert!(!chat.listens(2));
        assert!(chat.listens(31), "VERA includes every House registry index");
        chat.local_player_defeated();
        assert!(chat.listens(2));
    }

    #[test]
    fn escape_spawn_cancel_is_admitted_in_offline_campaign_and_skirmish_only() {
        assert!(spawn_cancel_allowed(
            SessionMode::Skirmish,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Lan,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Wol,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            true,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            true,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            false,
            true,
            false
        ));
    }

    #[test]
    fn ai_command_parses_a_level_and_an_optional_computer() {
        assert_eq!(
            parse_skirmish_command("/ai"),
            Ok(SkirmishCommand::Ai {
                level: None,
                house: None
            })
        );
        assert_eq!(
            parse_skirmish_command("/ai hard"),
            Ok(SkirmishCommand::Ai {
                level: Some(AiLevel::Hard),
                house: None
            })
        );
        assert_eq!(
            parse_skirmish_command("/ai EASY Computer1"),
            Ok(SkirmishCommand::Ai {
                level: Some(AiLevel::Easy),
                house: Some("Computer1".to_owned())
            })
        );
        assert_eq!(
            parse_skirmish_command("/ai 困难"),
            Ok(SkirmishCommand::Ai {
                level: Some(AiLevel::Hard),
                house: None
            })
        );
        assert_eq!(
            parse_skirmish_command("/ai normal Computer1 extra"),
            Err("VERA:CheatUsage")
        );
        assert_eq!(parse_skirmish_command("/ai brutal"), Err("VERA:CheatUsage"));
        assert_eq!(
            parse_skirmish_command("/ai income 150"),
            Ok(SkirmishCommand::AiIncome(150))
        );
        assert_eq!(parse_skirmish_command("/ai income"), Err("VERA:CheatUsage"));
        assert_eq!(
            parse_skirmish_command("/ai income lots"),
            Err("VERA:CheatUsage")
        );
    }

    #[test]
    fn ore_and_elite_commands_parse() {
        assert_eq!(
            parse_skirmish_command("/money"),
            Ok(SkirmishCommand::ToggleMoney)
        );
        assert_eq!(
            parse_skirmish_command("/money 5000"),
            Ok(SkirmishCommand::Apply(SkirmishCheat::Money(5000)))
        );
        assert_eq!(
            parse_skirmish_command("/build"),
            Ok(SkirmishCommand::ToggleBuild)
        );
        assert_eq!(
            parse_skirmish_command("/reveal"),
            Ok(SkirmishCommand::ToggleReveal)
        );
        assert_eq!(
            parse_skirmish_command("/power"),
            Ok(SkirmishCommand::TogglePower)
        );
        assert_eq!(
            parse_skirmish_command("/build anywhere open"),
            Ok(SkirmishCommand::BuildAnywhere(Some(true)))
        );
        assert_eq!(
            parse_skirmish_command("/build anywhere close"),
            Ok(SkirmishCommand::BuildAnywhere(Some(false)))
        );
        assert_eq!(
            parse_skirmish_command("/build anywhere"),
            Ok(SkirmishCommand::BuildAnywhere(None))
        );
        assert_eq!(
            parse_skirmish_command("/buildanywhere 开"),
            Ok(SkirmishCommand::BuildAnywhere(Some(true)))
        );
        assert_eq!(
            parse_skirmish_command("/build anywhere maybe"),
            Err("VERA:CheatUsage")
        );
        assert_eq!(
            parse_skirmish_command("/infinitepower"),
            Ok(SkirmishCommand::TogglePower)
        );
        assert_eq!(
            parse_skirmish_command("/repair"),
            Ok(SkirmishCommand::ToggleRepair)
        );
        assert_eq!(
            parse_skirmish_command("/autorepair"),
            Ok(SkirmishCommand::ToggleRepair)
        );
        assert_eq!(
            parse_skirmish_command("/fullmap"),
            Ok(SkirmishCommand::ToggleReveal)
        );
        assert_eq!(
            parse_skirmish_command("/ore"),
            Ok(SkirmishCommand::ToggleOre)
        );
        assert_eq!(parse_skirmish_command("/elite"), Ok(SkirmishCommand::Elite));
        assert_eq!(
            parse_skirmish_command("/promote"),
            Ok(SkirmishCommand::Elite)
        );
        assert_eq!(parse_skirmish_command("/ore now"), Err("VERA:CheatUsage"));
    }

    #[test]
    fn watcher_chat_opens_on_open_chat_keys_and_submits_or_cancels() {
        assert!(opens_watcher_chat(
            &Key::Named(NamedKey::Enter),
            false,
            false
        ));
        assert!(opens_watcher_chat(&Key::Named(NamedKey::End), false, false));
        assert!(opens_watcher_chat(
            &Key::Character("\\".into()),
            false,
            false
        ));
        assert!(opens_watcher_chat(&Key::Character("\\".into()), true, true));
        assert!(!opens_watcher_chat(
            &Key::Named(NamedKey::Enter),
            true,
            false
        ));
        assert!(!opens_watcher_chat(
            &Key::Named(NamedKey::Enter),
            false,
            true
        ));
        assert!(!opens_watcher_chat(&Key::Named(NamedKey::End), false, true));
        assert!(!opens_watcher_chat(
            &Key::Named(NamedKey::Backspace),
            false,
            false
        ));

        let mut chat = ChatState::default();
        let mut list = crate::ui::messages::MessageList::scenario();
        list.set_width(640);
        chat.target = ChatTarget::Watcher;
        assert!(list.add_edit("Watcher: ", [0.8; 3], false));
        for unit in "gg wp!".encode_utf16() {
            assert_eq!(
                chat.watcher_post(list.input(EditKey::Unit(unit), &|s| s.len() as i32)),
                None
            );
        }
        assert_eq!(
            chat.watcher_post(list.input(EditKey::Enter, &|s| s.len() as i32)),
            Some(WatcherPost::Message("gg wp!".into()))
        );
        assert_eq!(chat.target, ChatTarget::None);

        // Escape cancels without emitting chat.
        chat.target = ChatTarget::Watcher;
        assert!(list.add_edit("Watcher: ", [0.8; 3], false));
        for unit in "draft".encode_utf16() {
            let _ = chat.watcher_post(list.input(EditKey::Unit(unit), &|s| s.len() as i32));
        }
        assert_eq!(
            chat.watcher_post(list.input(EditKey::Escape, &|s| s.len() as i32)),
            None
        );
        assert_eq!(chat.target, ChatTarget::None);

        // Local mute/unmute slash commands work on whole lines and never emit chat.
        assert_eq!(watcher_mute_command("/mutewatchers"), Some(true));
        assert_eq!(watcher_mute_command(" /Mute  Watchers "), Some(true));
        assert_eq!(watcher_mute_command("/unmutewatchers"), Some(false));
        assert_eq!(watcher_mute_command("/unmute watchers"), Some(false));
        assert_eq!(watcher_mute_command("/mute watchers now"), None);
        assert_eq!(watcher_mute_command("mutewatchers"), None);

        chat.target = ChatTarget::Watcher;
        assert_eq!(
            chat.watcher_post(EditInput::Sent("/mutewatchers ".into())),
            Some(WatcherPost::SetMuted(true))
        );
        assert_eq!(
            chat.watcher_post(EditInput::Sent("/unmute watchers ".into())),
            Some(WatcherPost::SetMuted(false))
        );
        // Overflowed tail never triggers a slash command.
        chat.target = ChatTarget::Watcher;
        assert_eq!(
            chat.watcher_post(EditInput::Overflowed("long prefix".into())),
            Some(WatcherPost::Message("long prefix".into()))
        );
        assert_eq!(
            chat.watcher_post(EditInput::Sent("/mutewatchers".into())),
            Some(WatcherPost::Message("/mutewatchers".into()))
        );

        // ChatState watcher mute state toggles independently of player defeat reset.
        assert!(!chat.watchers_muted());
        chat.set_watchers_muted(true);
        assert!(chat.watchers_muted());
        chat.set_listens(2, false);
        chat.local_player_defeated();
        assert!(chat.listens(2));
        assert!(chat.watchers_muted());
        chat.set_watchers_muted(false);
        assert!(!chat.watchers_muted());
    }

    #[test]
    fn touch_chat_target_routes_watchers_and_refuses_replays() {
        assert_eq!(touch_chat_target(false, true, false), None);
        assert_eq!(touch_chat_target(true, true, false), None);
        assert_eq!(touch_chat_target(false, true, true), None);
        assert_eq!(
            touch_chat_target(true, false, false),
            Some(ChatTarget::Watcher)
        );
        assert_eq!(
            touch_chat_target(true, false, true),
            Some(ChatTarget::Watcher)
        );
        assert_eq!(
            touch_chat_target(false, false, true),
            Some(ChatTarget::Skirmish)
        );
        assert_eq!(
            touch_chat_target(false, false, false),
            Some(ChatTarget::Listeners)
        );
    }

    pub(super) fn test_message_ctx<'a>(
        messages: &'a mut MatchMessagesState,
        bit_font: &'a crate::render::bit_font::BitFont,
        sim_runtime: &'a SimHost,
        rules: &'a crate::rules::ruleset::RuleSet,
        house_colors: &'a crate::map::houses::HouseColorMap,
        width: i32,
    ) -> MessageCtx<'a> {
        let mut ctx = MessageCtx {
            messages,
            bit_font,
            sim_runtime,
            rules: Some(rules),
            house_colors,
            now_ms: 0,
            replay_playback: false,
            lane: crate::app::presentation::sidebar_surface::MessageLaneView {
                x: 0,
                y: 0,
                width,
                typing: false,
            },
            detailed_eva_text: false,
            campaign_faction_colors: false,
        };
        ctx.sync_view();
        ctx
    }

    #[test]
    fn watcher_chat_edit_disables_overflow_and_emits_single_message_on_send_line() {
        let glyphs: Vec<(u16, u32)> = (0x20u16..=0x7Eu16).map(|cp| (cp, 5)).collect();
        let font = crate::render::bit_font::tests::make_test_font(&glyphs, 5);
        let sim_runtime = SimHost::without_drivers_for_test();
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[AudioVisual]\nMessageDelay=1\n"),
        )
        .unwrap();
        let house_colors = crate::map::houses::HouseColorMap::default();
        let strings = Strings::new(None);
        let long = "a".repeat(140);

        // Wide lane (hits 97-unit edit cap) and narrow lane (hits pixel width cap):
        // neither may emit split overflow chunks that would trip the watcher cooldown.
        for width in [1200, 260] {
            let mut messages = MatchMessagesState::default();
            let mut session = MatchSession::default();
            let mut beacons = BeaconManager::default();
            let ime = ImeState::default();
            let mut effects = ChatEffects::default();
            let mut ctx = test_message_ctx(
                &mut messages,
                &font,
                &sim_runtime,
                &rules,
                &house_colors,
                width,
            );

            send_line(
                &mut ctx,
                &mut session,
                &mut beacons,
                &ime,
                &strings,
                SessionMode::Wol,
                true,
                Some("Spec"),
                false,
                &long,
                &mut effects,
            );
            assert_eq!(
                effects.watcher_chats.len(),
                1,
                "width={width} must emit one bounded watcher message without overflow splits"
            );
            assert!(effects.watcher_chats[0].encode_utf16().count() <= 97);
            assert!(!ctx.messages.editing());
            assert_eq!(ctx.messages.chat().target, ChatTarget::None);
        }
    }

    #[test]
    fn player_chat_apply_input_intercepts_watcher_mute_commands_locally() {
        let glyphs: Vec<(u16, u32)> = (0x20u16..=0x7Eu16).map(|cp| (cp, 5)).collect();
        let font = crate::render::bit_font::tests::make_test_font(&glyphs, 5);
        let sim_runtime = SimHost::without_drivers_for_test();
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[AudioVisual]\nMessageDelay=1\n"),
        )
        .unwrap();
        let house_colors = crate::map::houses::HouseColorMap::default();
        let strings = Strings::new(None);
        let mut messages = MatchMessagesState::default();
        let mut session = MatchSession::default();
        let mut beacons = BeaconManager::default();
        let ime = ImeState::default();
        let mut ctx = test_message_ctx(
            &mut messages,
            &font,
            &sim_runtime,
            &rules,
            &house_colors,
            800,
        );

        let submit_player_line = |ctx: &mut MessageCtx<'_>,
                                  session: &mut MatchSession,
                                  beacons: &mut BeaconManager,
                                  line: &str,
                                  overflowed: bool| {
            let mut effects = ChatEffects::default();
            let (list, chat) = ctx.messages.list_and_chat_mut();
            assert!(list.add_edit("Host: ", [1.0; 3], true));
            chat.target = ChatTarget::All;
            chat.overflow = overflowed.then_some(LineKind::Message);
            for unit in line.encode_utf16() {
                apply_input(
                    ctx,
                    session,
                    beacons,
                    &ime,
                    &strings,
                    SessionMode::Wol,
                    EditKey::Unit(unit),
                    &mut effects,
                );
            }
            apply_input(
                ctx,
                session,
                beacons,
                &ime,
                &strings,
                SessionMode::Wol,
                EditKey::Enter,
                &mut effects,
            );
            effects
        };

        // Whole-line `/mutewatchers` toggles local mute, posts notice, and sends nothing.
        let effects =
            submit_player_line(&mut ctx, &mut session, &mut beacons, "/mutewatchers", false);
        assert!(ctx.messages.chat().watchers_muted());
        assert_eq!(ctx.messages.chat().target, ChatTarget::None);
        assert!(effects.watcher_chats.is_empty());
        assert!(session.take_network_send_requests().is_empty());
        assert!(
            ctx.messages
                .messages()
                .iter()
                .any(|m| m.text == crate::i18n::tr("VERA:WatcherChatMuted"))
        );

        // Overflowed tail must NOT trigger `/unmutewatchers`.
        let _ = submit_player_line(
            &mut ctx,
            &mut session,
            &mut beacons,
            "/unmutewatchers",
            true,
        );
        assert!(ctx.messages.chat().watchers_muted());

        // Whole-line `/unmute watchers` restores watcher chat locally without broadcasting.
        let _ = submit_player_line(
            &mut ctx,
            &mut session,
            &mut beacons,
            "/unmute watchers",
            false,
        );
        assert!(!ctx.messages.chat().watchers_muted());
        assert!(session.take_network_send_requests().is_empty());
        assert!(
            ctx.messages
                .messages()
                .iter()
                .any(|m| m.text == crate::i18n::tr("VERA:WatcherChatUnmuted"))
        );
    }
}
