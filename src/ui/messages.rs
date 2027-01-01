//! Chat/system message list model (study §3.1 / contract §4): a bounded list
//! of text-label rows over the tactical viewport. Pure: text measurement is
//! injected (`measure: &dyn Fn(&str) -> i32`, pixels) so the model never
//! touches the renderer; deadlines are injected `now_ms` values. The app
//! driver supplies the advancing process wall clock. Offline pauses defer
//! Manage; expired rows disappear on the first poll after the pause.
//!
//! ## Dependency rules
//! - ui/ module: std only — no render/, assets/, audio/, net/.

/// Slot-pool cap (native list walks up to 0xE label slots).
pub const MESSAGE_SLOTS: usize = 14;
/// Per-slot text cap (162 wide chars incl. the terminator).
pub const MESSAGE_SLOT_CHARS: usize = 161;
/// Per-line char cap handed to the fitter (native cap 0x6F — contract §4.2 step 4).
pub const MESSAGE_LINE_FIT_CHARS: usize = 111;
/// Pixel pad subtracted from the width budget (native `budget = MaxWidth −
/// prefix_width − 8`).
pub const MESSAGE_WIDTH_PAD_PX: i32 = 8;
/// Row stride (native Init hardcodes 0x13 = 19 px — NOT the font height).
pub const MESSAGE_LINE_HEIGHT_PX: i32 = 19;
/// Prefix separator (native wide ":" literal).
pub const MESSAGE_PREFIX_SEPARATOR: &str = ":";
/// Retail visible-message cap (Init maxMsg=6; clamped ≤ MESSAGE_SLOTS).
pub const MESSAGE_MAX_VISIBLE_RETAIL: usize = 6;
/// The units behind a TextLabel's reveal count that blend toward white;
/// the renderer's Path-A reveal draws this span.
pub const TEXT_LABEL_HIGHLIGHT_UNITS: u32 = 8;
/// Read_Scenario's Init MaxChars `0x62` (`0x00684ABB`, clamp `0x70`): the
/// edit holds at most `MaxChars − 1` typed units.
const MESSAGE_EDIT_MAX_CHARS: usize = 0x62;
/// Init's OverflowStart `0x14` and OverflowEnd `0x62`, which Init clamps to
/// `MaxChars − 1` (`0x005D3A60`).
const MESSAGE_OVERFLOW_START: usize = 0x14;
const MESSAGE_OVERFLOW_END: usize = MESSAGE_EDIT_MAX_CHARS - 1;
/// Input's width margin: a unit stays only while the whole edit line is
/// narrower than the width limit minus 10 (`0x005D4510`).
const MESSAGE_EDIT_WIDTH_MARGIN_PX: i32 = 10;
/// Init's anchors as Read_Scenario (`0x00684A9A..0x00684AC9`) and
/// Set_View_Dimensions (`0x004A8B9B..0x004A8BB8`) pass them: X = tactical
/// x + 3, Y = tactical y, Width = tactical w − 6, of which Init `0x005D3A60`
/// keeps Width − 8.
pub const MESSAGE_X_INSET: i32 = 3;
const MESSAGE_INIT_WIDTH_INSET: i32 = 6 + 8;
/// SetWidth `0x005D4AD0` keeps its argument − 8; Set_View_Dimensions
/// passes the whole tactical width (`0x004A8BBD..0x004A8BC9`).
const MESSAGE_SET_WIDTH_INSET: i32 = 8;
/// VERA: how long a status notice's state must hold before the list shows
/// the change ([`MessageList::show_notice`]), so a state that comes and goes
/// within it adds or removes no row.
pub const NOTICE_SETTLE_MS: u64 = 1_000;

/// VERA: where a status notice belongs. gamemd has no such rows: they say
/// what VERA's online play and replays are doing, among the other messages.
/// Each place shows at most one notice at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeSlot {
    /// The game server connection: reconnecting, catching up, rejoining.
    Network,
    /// The shared pause.
    Pause,
    /// Replay playback.
    Replay,
}

/// How a [`NoticeSlot`] responds to state changes in [`MessageList::show_notice_with_cadence`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeCadence {
    /// Wait [`NOTICE_SETTLE_MS`] before showing or changing text (default).
    Settled,
    /// Live progress notice (e.g. fast-forward catch-up percentage/clock):
    /// updates in place without resetting its settle timer, appears immediately
    /// when `immediate` is true, and clears immediately when catch-up ends.
    LiveProgress { immediate: bool },
}

/// One [`NoticeSlot`]: the text the list shows, or showed until its rows
/// expired, and the text its state asks for, since when.
#[derive(Debug, Clone, Default, PartialEq)]
struct NoticeState {
    shown: Option<String>,
    wanted: Option<String>,
    wanted_since_ms: u64,
    wanted_live_progress: bool,
    shown_live_progress: bool,
}

/// One live message row.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub rgb: [f32; 3],
    /// None = never expires (native timeout −1 → deadline 0).
    pub deadline_ms: Option<u64>,
    /// Screen Y, restacked after every insert/expiry.
    pub y: i32,
    /// TextLabel+41/+44/+48. The list owns this state through insertion,
    /// painting, eviction and expiry; renderers only read the current count.
    reveal: Option<MessageReveal>,
    /// VERA: the status notice this row shows.
    notice: Option<NoticeSlot>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct MessageReveal {
    count: u32,
    last_wall_ms: u32,
}

impl Message {
    /// The edit line as a row to draw.
    pub fn edit_row(edit: &EditLine) -> Self {
        Self {
            text: edit.text.clone(),
            rgb: edit.rgb,
            deadline_ms: None,
            y: edit.y,
            reveal: None,
            notice: None,
        }
    }

    /// VERA: a status notice without a deadline stays while its state lasts.
    fn held(&self) -> bool {
        self.notice.is_some() && self.deadline_ms.is_none()
    }

    /// Original434500: zero draws the whole string; a positive count draws
    /// that many UTF-16 units, with a trailing eight-unit highlight.
    pub fn reveal_count(&self) -> u32 {
        self.reveal.map_or(0, |reveal| reveal.count)
    }
}

/// Outcome of an `add_message` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddOutcome {
    /// Number of rows added (≥1 when the text wrapped).
    pub added: usize,
    /// True when the caller should play the insert sound (top-level
    /// non-silent adds only; wrapped continuation rows are always silent).
    pub play_sound: bool,
}

/// One `add_message` request — the per-message inputs grouped so the call
/// signature stays small (the clock and measurer are passed separately
/// because they belong to the caller, not the message).
#[derive(Debug, Clone, Copy)]
pub struct MessagePost<'a> {
    /// Optional sender prefix, composed as `prefix:` before the text.
    pub prefix: Option<&'a str>,
    pub text: &'a str,
    pub rgb: [f32; 3],
    /// None = never expires (native timeout −1 → deadline 0).
    pub timeout_ms: Option<u64>,
    /// Silent adds neither request the insert sound nor enable typing reveal
    /// (original5D3D95..5D3DBD); see [`MessageList::set_typing`].
    pub silent: bool,
}

/// The live edit line (MessageList `+0x19` editing, `+0x24` label,
/// `+0x28` buffer, `+0x2B0` Index, `+0x2B4` Start). The edit sits at the
/// list's own X/Y (Init EditX/EditY −1).
#[derive(Debug, Clone, PartialEq)]
struct MessageEdit {
    /// The prefix, then the typed UTF-16 units. Index is its length.
    buffer: Vec<u16>,
    /// Start: the prefix length, which Backspace never crosses.
    start: usize,
    rgb: [f32; 3],
    /// `+0x18`: split an overfull line instead of refusing the unit.
    overflow: bool,
    /// Input methods own an editable draft until Enter. These offsets
    /// mark where the visible line has scrolled through the buffer.
    draft_breaks: Option<Vec<usize>>,
    /// The edit label's `+0x40`, which TextLabel vt+0x6C (`0x0072A4A8`)
    /// reads as "draw nothing".
    hidden: bool,
}

impl MessageEdit {
    fn visible_start(&self) -> usize {
        self.draft_breaks
            .as_ref()
            .and_then(|breaks| breaks.last())
            .copied()
            .unwrap_or(self.start)
    }

    fn visible_line(&self) -> String {
        let start = self.visible_start();
        if start == self.start {
            return String::from_utf16_lossy(&self.buffer);
        }
        let mut text = String::from_utf16_lossy(&self.buffer[..self.start]);
        text.push_str(&String::from_utf16_lossy(&self.buffer[start..]));
        text
    }
}

/// One key as Input `0x005D4510` decodes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    /// A character unit (WM_CHAR, or End's mapped `\`).
    Unit(u16),
    /// The mapped `8` of a WM_CHAR backspace or of Home; a raw VK_BACK
    /// deletes nothing.
    Delete,
    Enter,
    Escape,
    /// Right mouse button: ends the edit; the game still sees the click.
    RightClick,
    /// Every other key: consumed, no effect.
    Other,
}

/// Input's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditInput {
    /// 0: nothing changed (also every key while no edit is open).
    Unchanged,
    /// 1: one unit appended.
    Typed,
    /// 2: the last typed unit removed.
    Deleted,
    /// 2: the edit ended with nothing to send.
    Ended,
    /// 3: Enter ended the edit with its appended space. A committed
    /// input-method draft can contain several lines of text.
    Sent(String),
    /// 4: the line overflowed. This chunk is cut off and sent; the edit
    /// stays open with the rest and the new unit.
    Overflowed(String),
}

/// The edit line as drawn: its label sits at the list's top.
#[derive(Debug, Clone, PartialEq)]
pub struct EditLine {
    pub text: String,
    pub rgb: [f32; 3],
    pub y: i32,
    /// Open but not drawn: the beacon label edit.
    pub hidden: bool,
}

/// MessageListClass, the session's one list at `0x00A8BC60`. Its rows are
/// the TextLabels Add_Message links, in order (NumMessages `0x005D4AA0`
/// and ComputeY `0x005D4BF0` are inlined into Add_Message, AddEdit,
/// RemoveEdit, Manage and Input, and have no callers of their own).
///
/// Absent on purpose, with no caller in gamemd: GetMessage `0x005D3F60`,
/// GetLabel `0x005D3F90`, SetEditFocus `0x005D41E0`, HasEditFocus
/// `0x005D41F0` (their virtual calls are inlined where the edit takes
/// focus) and SetEditColor `0x005D4410`. ConcatMessage `0x005D3FC0`
/// appends to a row with the same id; its one caller `0x0064A630` handles
/// the modem/serial chat packet `0x68`, reached only in GameMode 1 or 2
/// (`0x00649347`, `0x006484DF`), which VERA lacks. The Constructor
/// `0x005D39D0` (Session's static constructor `0x00697256`) is
/// [`MessageList::scenario`] before its first anchor; the Destructor
/// `0x005D3A40` runs only from the process-exit teardown `0x00697A58`.
#[derive(Debug)]
pub struct MessageList {
    x: i32,
    y: i32,
    max_visible: usize,
    max_width_px: i32,
    /// The pixels the anchor takes off the tactical width: Init's 14 until
    /// SetWidth leaves 8.
    width_inset: i32,
    messages: Vec<Message>,
    edit: Option<MessageEdit>,
    /// Add_Message's per-mode reveal gate: LANScrollText `[0xA8D1F8]` in
    /// GameMode 3, WOLScrollText `[0xA8D1F9]` in 4, always on otherwise.
    typing: bool,
    /// VERA: one per [`NoticeSlot`], in its order.
    notices: [NoticeState; 3],
}

impl MessageList {
    pub fn new(x: i32, y: i32, max_visible: usize, max_width_px: i32) -> Self {
        Self {
            x,
            y,
            max_visible: max_visible.min(MESSAGE_SLOTS),
            max_width_px,
            width_inset: MESSAGE_INIT_WIDTH_INSET,
            messages: Vec::with_capacity(MESSAGE_SLOTS),
            edit: None,
            typing: true,
            notices: Default::default(),
        }
    }

    /// Init `0x005D3A60` with the arguments Read_Scenario (`0x00684AC9`)
    /// and Set_View_Dimensions (`0x004A8BB8`) pass: no rows, no edit, six
    /// rows at most. [`Self::set_view`] anchors it to the tactical view.
    pub fn scenario() -> Self {
        Self::new(MESSAGE_X_INSET, 0, MESSAGE_MAX_VISIBLE_RETAIL, 0)
    }

    /// Anchor to the tactical viewport: x = tactical_x + 3, y = tactical_y,
    /// width = tactical_w less Init's 14 or SetWidth's 8. VERA re-anchors
    /// whenever its window resizes; a width change then drops a live edit
    /// without a message, as Set_View_Dimensions' Init does.
    /// RESIDUAL: that Init also deletes every row; VERA keeps them.
    pub fn set_view(&mut self, tactical_x: i32, tactical_y: i32, tactical_w: i32) {
        let max_width_px = (tactical_w - self.width_inset).max(0);
        if max_width_px != self.max_width_px && self.edit.is_some() {
            self.end_edit();
        }
        self.x = tactical_x + MESSAGE_X_INSET;
        self.y = tactical_y;
        self.max_width_px = max_width_px;
        self.restack();
    }

    /// SetWidth `0x005D4AD0`, which Set_View_Dimensions calls right after
    /// its Init (`0x004A8BC9`): the list, its rows and an open edit keep
    /// `tactical_w − 8`, 6 px wider than Init left them.
    pub fn set_width(&mut self, tactical_w: i32) {
        self.width_inset = MESSAGE_SET_WIDTH_INSET;
        self.max_width_px = (tactical_w - self.width_inset).max(0);
    }

    /// The mode's reveal gate for later non-silent adds.
    pub fn set_typing(&mut self, typing: bool) {
        self.typing = typing;
    }

    /// `+0x19`: an edit line is open.
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    pub fn edit_line(&self) -> Option<EditLine> {
        self.edit.as_ref().map(|edit| EditLine {
            text: edit.visible_line(),
            rgb: edit.rgb,
            y: self.y,
            hidden: edit.hidden,
        })
    }

    /// The open edit's typed units, past the prefix: what GetEditBuffer
    /// `0x005D4400` points at while the edit is open.
    pub fn edit_typed(&self) -> Option<&[u16]> {
        self.edit.as_ref().map(|edit| &edit.buffer[edit.start..])
    }

    /// Restore a chat-box draft atomically. A whole line from the phone
    /// keyboard can be wider than the legacy edit. Replaying keystrokes
    /// would silently discard text, potentially shortening the address.
    pub fn restore_box_draft(&mut self, draft: &str) {
        if let Some(edit) = &mut self.edit {
            edit.buffer.truncate(edit.start);
            edit.buffer.extend(draft.encode_utf16());
            edit.draft_breaks = None;
        }
    }

    /// Keep the entire composition editable, including any further keys.
    /// Watcher and beacon edits already refuse overflow.
    pub fn defer_overflow(&mut self) {
        if let Some(edit) = &mut self.edit
            && edit.overflow
        {
            edit.draft_breaks.get_or_insert_with(Vec::new);
        }
    }

    pub fn has_composed_draft(&self) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|edit| edit.draft_breaks.is_some())
    }

    /// Starts of drafts the player has seen after the first line scrolled
    /// away. A command can begin at any such boundary.
    pub fn draft_continuations(&self) -> impl Iterator<Item = &[u16]> {
        self.edit.iter().flat_map(|edit| {
            edit.draft_breaks.iter().flatten().map(|&start| {
                let tail = &edit.buffer[start..];
                &tail[..tail.len().min(MESSAGE_EDIT_MAX_CHARS)]
            })
        })
    }

    /// The beacon branch's `[label + 0x40] = 1` after AddEdit
    /// (`0x0055E5C1`): the edit stays open and takes keys, unseen.
    pub fn hide_edit(&mut self) {
        if let Some(edit) = self.edit.as_mut() {
            edit.hidden = true;
        }
    }

    /// The lane's box in the frame: origin, width and the rows it may fill.
    /// A long press inside it opens the chat on Android.
    pub fn lane_box(&self) -> (i32, i32, i32, i32) {
        (
            self.x,
            self.y,
            self.max_width_px,
            self.max_visible as i32 * MESSAGE_LINE_HEIGHT_PX,
        )
    }

    /// The open edit's typed text and end caret in characters, for Android.
    /// The keyboard edits only the text after the prefix.
    pub fn edit_ime_state(&self) -> Option<(String, usize)> {
        self.edit.as_ref().map(|edit| {
            let typed = edit.buffer.get(edit.start..).unwrap_or(&[]);
            let text = String::from_utf16_lossy(typed);
            let caret = text.chars().count();
            (text, caret)
        })
    }

    /// AddEdit `0x005D4210`: refused while an edit is open. Evicts the
    /// oldest row when the list is full, opens the edit with `prefix`,
    /// moves the rows one line down and lowers the row cap by one. The
    /// caller sets the overflow byte `+0x18`.
    pub fn add_edit(&mut self, prefix: &str, rgb: [f32; 3], overflow: bool) -> bool {
        if self.edit.is_some() {
            return false;
        }
        if self.max_visible < self.messages.len() + 1 && !self.messages.is_empty() {
            self.evict_oldest();
        }
        let buffer: Vec<u16> = prefix.encode_utf16().collect();
        self.edit = Some(MessageEdit {
            start: buffer.len(),
            buffer,
            rgb,
            overflow,
            draft_breaks: None,
            hidden: false,
        });
        self.restack();
        self.max_visible = self.max_visible.saturating_sub(1);
        true
    }

    /// Input `0x005D4510` for one decoded key.
    pub fn input(&mut self, key: EditKey, measure: &dyn Fn(&str) -> i32) -> EditInput {
        let limit = self.max_width_px - MESSAGE_EDIT_WIDTH_MARGIN_PX;
        let Some(edit) = self.edit.as_mut() else {
            return EditInput::Unchanged;
        };
        match key {
            EditKey::RightClick | EditKey::Escape => {
                self.end_edit();
                EditInput::Ended
            }
            EditKey::Delete => {
                if edit.buffer.len() > edit.start {
                    edit.buffer.pop();
                    if edit.buffer.len() == edit.start {
                        edit.draft_breaks = None;
                    }
                    if let Some(breaks) = &mut edit.draft_breaks
                        && breaks.last() == Some(&edit.buffer.len())
                    {
                        breaks.pop();
                    }
                    EditInput::Deleted
                } else {
                    EditInput::Unchanged
                }
            }
            EditKey::Enter => {
                let typed = edit.buffer.len() - edit.start;
                if typed == 0 {
                    self.end_edit();
                    return EditInput::Ended;
                }
                if edit.buffer.len() - edit.visible_start() < MESSAGE_EDIT_MAX_CHARS - 1 {
                    edit.buffer.push(u16::from(b' '));
                }
                // The caller sends GetEditBuffer `0x005D4400`: the buffer
                // past Start, the prefix.
                let text = String::from_utf16_lossy(&edit.buffer[edit.start..]);
                self.end_edit();
                EditInput::Sent(text)
            }
            EditKey::Unit(unit) if unit >= 0x20 => {
                let start = edit.visible_start();
                if edit.buffer.len() - start < MESSAGE_EDIT_MAX_CHARS - 1 {
                    edit.buffer.push(unit);
                    if measure(&edit.visible_line()) < limit {
                        return EditInput::Typed;
                    }
                    edit.buffer.pop();
                }
                if !edit.overflow {
                    return EditInput::Unchanged;
                }
                let typed = &edit.buffer[start..];
                let cut = trim_message_cut(typed, MESSAGE_OVERFLOW_START, MESSAGE_OVERFLOW_END);
                if let Some(breaks) = &mut edit.draft_breaks {
                    // Even a lane too small for one glyph must retain it.
                    // A low surrogate belongs with the preceding high one.
                    let next = typed.get(cut).copied().unwrap_or(unit);
                    let split = if (0xDC00..=0xDFFF).contains(&next)
                        && cut > 0
                        && (0xD800..=0xDBFF).contains(&typed[cut - 1])
                    {
                        cut - 1
                    } else {
                        cut
                    };
                    if split > 0 {
                        breaks.push(start + split);
                    }
                    edit.buffer.push(unit);
                    return EditInput::Typed;
                }
                let chunk = String::from_utf16_lossy(&typed[..cut]);
                edit.buffer.drain(edit.start..edit.start + cut);
                edit.buffer.push(unit);
                EditInput::Overflowed(chunk)
            }
            EditKey::Unit(_) | EditKey::Other => EditInput::Unchanged,
        }
    }

    /// Every end-of-edit path (RemoveEdit `0x005D4390` and Input's
    /// copies): the rows move back up and the row cap returns.
    fn end_edit(&mut self) {
        if self.edit.take().is_some() {
            self.restack();
            self.max_visible += 1;
        }
    }

    pub fn x(&self) -> i32 {
        self.x
    }

    /// Rows in walk order = insertion order = top-to-bottom (G20 analogue on
    /// the list's own walk).
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Add_Message `0x005D3BA0`: compose prefix+":"+fitted text, evict the
    /// head when full, tail-insert, restack, recurse silently on the
    /// remainder.
    pub fn add_message(
        &mut self,
        post: &MessagePost,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
    ) -> AddOutcome {
        let mut outcome = AddOutcome {
            added: 0,
            play_sound: false,
        };
        self.add_inner(
            post,
            post.text,
            post.silent,
            None,
            now_ms,
            measure,
            &mut outcome,
        );
        outcome
    }

    /// VERA: bring `slot`'s status notice in step with its state. `post` is
    /// what the state asks the list to show now, `None` nothing. A change
    /// reaches the list once it has held for [`NOTICE_SETTLE_MS`]: the old
    /// notice's rows go and the new one is added as Add_Message adds a row.
    /// A notice without a timeout stays while its state lasts: it never
    /// expires, and eviction passes over it. One with a timeout expires as
    /// any row does and does not come back while its state lasts.
    pub fn show_notice(
        &mut self,
        slot: NoticeSlot,
        post: Option<&MessagePost>,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
    ) {
        self.show_notice_with_cadence(slot, post, NoticeCadence::Settled, now_ms, measure);
    }

    /// The status notice `slot` shows, for a page that draws no message rows.
    pub fn notice(&self, slot: NoticeSlot) -> Option<&str> {
        self.notices[slot as usize].shown.as_deref()
    }

    /// Like [`Self::show_notice`], with explicit [`NoticeCadence`] so live
    /// catch-up progress can appear, update in place, and clear cleanly without
    /// waiting a full second on every percentage tick.
    pub fn show_notice_with_cadence(
        &mut self,
        slot: NoticeSlot,
        post: Option<&MessagePost>,
        cadence: NoticeCadence,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
    ) {
        let notice = &mut self.notices[slot as usize];
        let wanted = post.map(|post| post.text);
        let live_progress = matches!(cadence, NoticeCadence::LiveProgress { .. }) && post.is_some();
        let immediate = match cadence {
            NoticeCadence::LiveProgress { immediate } => {
                post.is_some() && (immediate || notice.shown_live_progress)
            }
            NoticeCadence::Settled => post.is_none() && notice.shown_live_progress,
        };
        if notice.wanted.as_deref() != wanted || notice.wanted_live_progress != live_progress {
            let keep_settle_timer = live_progress && notice.wanted_live_progress;
            notice.wanted = wanted.map(str::to_owned);
            notice.wanted_live_progress = live_progress;
            if !keep_settle_timer {
                notice.wanted_since_ms = now_ms;
            }
        }
        if notice.shown.as_deref() == wanted {
            return;
        }
        if !immediate && now_ms.saturating_sub(notice.wanted_since_ms) < NOTICE_SETTLE_MS {
            return;
        }
        notice.shown = notice.wanted.clone();
        notice.shown_live_progress = live_progress;
        self.messages.retain(|message| message.notice != Some(slot));
        self.restack();
        if let Some(post) = post {
            let mut outcome = AddOutcome {
                added: 0,
                play_sound: false,
            };
            self.add_inner(
                post,
                post.text,
                post.silent,
                Some(slot),
                now_ms,
                measure,
                &mut outcome,
            );
        }
    }

    /// Add_Message's and AddEdit's eviction of the head row. VERA passes
    /// over a status notice that stays while its state lasts; a list of
    /// nothing else still loses its head.
    fn evict_oldest(&mut self) {
        let oldest = self
            .messages
            .iter()
            .position(|message| !message.held())
            .unwrap_or(0);
        self.messages.remove(oldest);
    }

    /// `text`/`silent` override the `post` fields: the wrap recursion re-adds
    /// the remainder with the SAME prefix/color/timeout but always silently.
    fn add_inner(
        &mut self,
        post: &MessagePost,
        text: &str,
        silent: bool,
        notice: Option<NoticeSlot>,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
        outcome: &mut AddOutcome,
    ) {
        if text.is_empty() {
            return;
        }
        // Step 2 — compose the prefix.
        let compose_prefix = match post.prefix {
            Some(p) => format!("{p}{MESSAGE_PREFIX_SEPARATOR}"),
            None => String::new(),
        };
        // Step 3 — pixel budget for the text part.
        let budget = self.max_width_px - measure(&compose_prefix) - MESSAGE_WIDTH_PAD_PX;
        if budget <= 0 {
            return;
        }
        // Step 4 — fit (unit cap + px budget, word break). Native would
        // recurse on the same text forever when nothing fits; VERA stops.
        let fit_bytes = count_fitting_units(text, budget, MESSAGE_LINE_FIT_CHARS, measure);
        if fit_bytes == 0 {
            return;
        }
        let mut line = compose_prefix;
        line.push_str(&text[..fit_bytes]);
        let line: String = line.chars().take(MESSAGE_SLOT_CHARS).collect();
        // Step 5 — evict the oldest once at the cap. The count includes an
        // open edit line, which AddEdit already took from the cap, so the
        // rows stop one short of it (0x005D3CAA..0x005D3CFF).
        if self.max_visible > 0
            && self.max_visible < self.messages.len() + usize::from(self.edit.is_some()) + 1
            && !self.messages.is_empty()
        {
            self.evict_oldest();
        }
        // Slot-pool guard (unreachable with retail max_visible ≤ 14).
        if self.messages.len() >= MESSAGE_SLOTS {
            return;
        }
        // Steps 6-12 — tail insert + restack.
        self.messages.push(Message {
            text: line,
            rgb: post.rgb,
            deadline_ms: post.timeout_ms.map(|t| now_ms + t),
            y: 0,
            reveal: (!silent && self.typing).then(MessageReveal::default),
            notice,
        });
        self.restack();
        outcome.added += 1;
        if !silent {
            outcome.play_sound = true;
        }
        // Step 13 — wrap recursion: skip control chars after the break, then
        // re-add the remainder with the SAME prefix, always silent.
        if fit_bytes < text.len() {
            let remainder = text[fit_bytes..].trim_start_matches(|c: char| (c as u32) < 0x20);
            if !remainder.is_empty() {
                self.add_inner(post, remainder, true, notice, now_ms, measure, outcome);
            }
        }
    }

    /// Manage `0x005D4430` — expiry: remove rows whose deadline passed strictly
    /// (`now > deadline`), then restack. Returns true when anything expired.
    /// Add5D3DD5 and Manage5D4449 use the same process timer887338/887340.
    /// The driver skips this call while Main_Tick is blocked, without
    /// subtracting that interval from `now_ms`. Source: original gamemd.exe.
    pub fn manage(&mut self, now_ms: u64) -> bool {
        let before = self.messages.len();
        self.messages
            .retain(|m| m.deadline_ms.is_none_or(|d| now_ms <= d));
        let expired = self.messages.len() != before;
        if expired {
            self.restack();
        }
        expired
    }

    /// Successful TextLabel paint72A5B1..72A609, once per drawn frame.
    /// Unlike expiry, reveal uses raw wrapping timeGetTime milliseconds,
    /// including time spent paused. First paint starts at one unit; subsequent
    /// paints consume complete16ms buckets and discard the remainder only
    /// when the count changes. Every paint still within the UTF-16 length
    /// requests MessageCharTyped, even when no new bucket elapsed.
    /// Returns requests, not admitted audio channels; audio owns admission.
    pub fn advance_reveal(&mut self, wall_ms: u32) -> usize {
        let mut sound_requests = 0;
        for message in &mut self.messages {
            let Some(reveal) = &mut message.reveal else {
                continue;
            };
            let previous = reveal.count;
            reveal.count = if previous == 0 {
                1
            } else {
                previous.wrapping_add(wall_ms.wrapping_sub(reveal.last_wall_ms) >> 4)
            };
            if previous != reveal.count {
                reveal.last_wall_ms = wall_ms;
            }
            if (reveal.count as i32) <= message.text.encode_utf16().count() as i32 {
                sound_requests += 1;
            }
        }
        sound_requests
    }

    /// Whether the next TextLabel paint (72A5B1..72A609) could differ from
    /// the last: a reveal not painted yet, or a count short of the text plus
    /// its highlight tail. Past that, each paint draws the same label and
    /// requests no MessageCharTyped, so a standing picture may skip paints.
    pub fn revealing(&self) -> bool {
        self.reveal_due(0, 0)
    }

    /// A new line needs its first paint immediately. Once it starts typing,
    /// count the wait from the paint that last advanced its text.
    pub fn reveal_due(&self, wall_ms: u32, interval_ms: u32) -> bool {
        self.messages.iter().any(|message| {
            message.reveal.is_some_and(|reveal| {
                reveal.count == 0
                    || (wall_ms.wrapping_sub(reveal.last_wall_ms) >= interval_ms
                        && u64::from(reveal.count)
                            < message.text.encode_utf16().count() as u64
                                + u64::from(TEXT_LABEL_HIGHLIGHT_UNITS))
            })
        })
    }

    fn restack(&mut self) {
        let base = self.y
            + if self.edit.is_some() {
                MESSAGE_LINE_HEIGHT_PX
            } else {
                0
            };
        for (i, m) in self.messages.iter_mut().enumerate() {
            m.y = base + i as i32 * MESSAGE_LINE_HEIGHT_PX;
        }
    }
}

/// Pack a submitted draft into ordinary edit-sized messages. Avoid
/// splitting a Unicode character or sending one packet per glyph when
/// the player's window was especially narrow.
pub fn submitted_lines(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut end = text.len();
        if end > MESSAGE_OVERFLOW_END {
            let mut units = 0;
            let mut cut = 0;
            for (index, ch) in text.char_indices() {
                units += ch.len_utf16();
                if units > MESSAGE_OVERFLOW_END {
                    end = cut;
                    break;
                }
                if units >= MESSAGE_OVERFLOW_START && (cut == 0 || ch <= ' ') {
                    cut = index + ch.len_utf8();
                }
            }
        }
        let (line, rest) = text.split_at(end);
        text = rest;
        Some(line)
    })
}

/// TrimMessage `0x005D4B20` with scandir 1: the cut is the largest length
/// in `min..=max` (max capped at the text length) whose last unit is below
/// `0x21`, else `min`. Native leaves a text shorter than `min` undefined;
/// the cut is capped at the text length.
fn trim_message_cut(text: &[u16], min: usize, max: usize) -> usize {
    let max = max.min(text.len());
    (min..=max)
        .rev()
        .find(|&cut| cut > 0 && text[cut - 1] < 0x21)
        .unwrap_or(min)
        .min(text.len())
}

/// BitFont::CountFittingUnits `0x00433F50` in wrap mode 1, as Add_Message
/// calls it (`0x005D3C76`, cap 0x6F). Units fit while the text so far stays
/// within the budget; reaching the cap, or a `\r`/`\n`, ends the line
/// after that unit. When a unit above 0x20 overflows, the line backs up to
/// just after the last unit at or below 0x20 before it, if any; an
/// overflowing space stays as the next line's first unit. Returns the
/// fitted byte length.
fn count_fitting_units(
    text: &str,
    budget_px: i32,
    max_units: usize,
    measure: &dyn Fn(&str) -> i32,
) -> usize {
    let mut units = 0usize;
    let mut fitted = 0usize;
    for (idx, ch) in text.char_indices() {
        let end = idx + ch.len_utf8();
        if measure(&text[..end]) > budget_px {
            if u32::from(ch) > 0x20
                && fitted != 0
                && let Some(brk) = text[..idx].rfind(|c: char| u32::from(c) <= 0x20)
            {
                return brk + 1;
            }
            return fitted;
        }
        fitted = end;
        units += ch.len_utf16();
        if units >= max_units || ch == '\r' || ch == '\n' {
            return fitted;
        }
    }
    fitted
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    /// 10 px per char monospace fake measure.
    fn mono(s: &str) -> i32 {
        s.chars().count() as i32 * 10
    }

    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

    fn list(max_visible: usize, width: i32) -> MessageList {
        MessageList::new(3, 0, max_visible, width)
    }

    fn post<'a>(
        prefix: Option<&'a str>,
        text: &'a str,
        timeout_ms: Option<u64>,
        silent: bool,
    ) -> MessagePost<'a> {
        MessagePost {
            prefix,
            text,
            rgb: WHITE,
            timeout_ms,
            silent,
        }
    }

    #[test]
    fn word_break_backs_up_to_last_space() {
        // budget 100 px = 10 chars; "hello worlds" breaks after "hello ".
        let fit = count_fitting_units("hello worlds", 100, 111, &mono);
        assert_eq!(&"hello worlds"[..fit], "hello ");
    }

    #[test]
    fn zero_budget_or_unfittable_adds_nothing() {
        let mut l = list(6, 5); // budget 5−0−8 < 0
        let o = l.add_message(&post(None, "text", None, false), 0, &mono);
        assert_eq!(o.added, 0);
        assert!(!o.play_sound);
        // First char wider than the budget → fit 0 → nothing.
        let mut l2 = list(6, 17); // budget 17−0−8 = 9 < 10
        let o = l2.add_message(&post(None, "x", None, false), 0, &mono);
        assert_eq!(o.added, 0);
    }

    #[test]
    fn manage_expires_strictly_after_deadline() {
        let mut l = list(6, 500);
        l.add_message(&post(None, "temp", Some(1000), true), 0, &mono);
        l.add_message(&post(None, "forever", None, true), 0, &mono);
        assert!(!l.manage(1000), "now == deadline: kept (strict >)");
        assert!(l.manage(1001), "now > deadline: expired");
        let texts: Vec<&str> = l.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["forever"], "0/None = never expires");
        assert_eq!(l.messages()[0].y, 0, "restacked after expiry");
    }

    #[test]
    fn first_poll_after_a_pause_expires_elapsed_deadlines() {
        let mut l = list(6, 500);
        l.add_message(&post(None, "temp", Some(4_000), true), 0, &mono);
        assert!(!l.manage(1_000));
        // The modal does not poll Manage. The process clock keeps running.
        assert_eq!(l.messages().len(), 1);
        assert!(l.manage(11_000));
        assert!(l.messages().is_empty());
    }

    #[test]
    fn typing_counts_utf16_paints_and_raw_wall_time_independently_of_expiry() {
        let mut l = list(6, 500);
        // Five UTF-16 units, including a surrogate pair and a space.
        l.add_message(&post(None, "A😀 B", Some(1_000), false), 0, &mono);
        assert_eq!(l.advance_reveal(100), 1);
        assert_eq!(l.messages()[0].reveal_count(), 1);
        assert_eq!(l.advance_reveal(115), 1, "requests every successful paint");
        assert_eq!(l.messages()[0].reveal_count(), 1);
        assert_eq!(l.advance_reveal(131), 1);
        assert_eq!(l.messages()[0].reveal_count(), 2);
        assert_eq!(l.advance_reveal(147), 1, "31ms remainder was discarded");
        assert_eq!(l.messages()[0].reveal_count(), 3);
        assert_eq!(
            l.advance_reveal(179),
            1,
            "count == UTF16 length still types"
        );
        assert_eq!(l.messages()[0].reveal_count(), 5);
        // Paint/reveal may be serviced while expiry polling is suspended.
        assert_eq!(l.messages().len(), 1);
        assert_eq!(l.advance_reveal(10_000), 0, "typing uses raw wall time");
        assert!(l.messages()[0].reveal_count() > 5 + 8);
        assert!(l.manage(11_000));
        assert_eq!(l.advance_reveal(11_001), 0, "expired labels own no state");
    }

    #[test]
    fn typing_clock_wraps_like_time_get_time_and_eviction_resets_new_rows() {
        let mut l = list(1, 500);
        l.add_message(&post(None, "abc", None, false), 0, &mono);
        assert_eq!(l.advance_reveal(u32::MAX - 7), 1);
        assert_eq!(l.advance_reveal(8), 1);
        assert_eq!(l.messages()[0].reveal_count(), 2);
        l.add_message(&post(None, "new", None, false), 0, &mono);
        assert_eq!(l.advance_reveal(100_000), 1);
        assert_eq!(l.messages()[0].reveal_count(), 1);
    }

    fn typed(list: &mut MessageList, text: &str) -> Vec<EditInput> {
        text.encode_utf16()
            .map(|unit| list.input(EditKey::Unit(unit), &mono))
            .collect()
    }

    #[test]
    fn composition_scrolls_and_backspace_reopens_the_previous_text() {
        let mut l = list(6, 90);
        assert!(l.add_edit("P:", WHITE, true));
        l.defer_overflow();
        assert_eq!(typed(&mut l, "abcdeX"), vec![EditInput::Typed; 6]);
        assert_eq!(l.edit_line().unwrap().text, "P:X");
        assert_eq!(l.edit_ime_state(), Some(("abcdeX".into(), 6)));
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(l.edit_line().unwrap().text, "P:abcde");
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent("abcd ".into())
        );
        assert!(l.add_edit("P:", WHITE, true));
        l.defer_overflow();
        typed(&mut l, "discard these words");
        l.set_view(0, 0, 700);
        assert!(l.edit_ime_state().is_none());
        assert!(l.add_edit("P:", WHITE, true));
        typed(&mut l, "ok");
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent("ok ".into())
        );
    }

    #[test]
    fn erasing_an_entire_composition_returns_to_normal_wrapping() {
        let mut l = list(6, 90);
        assert!(l.add_edit("P:", WHITE, true));
        l.defer_overflow();
        typed(&mut l, "abcdef");
        for _ in 0..6 {
            assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        }
        assert!(!l.has_composed_draft());
        assert_eq!(
            typed(&mut l, "abcdef").last(),
            Some(&EditInput::Overflowed("abcde".into()))
        );
    }

    #[test]
    fn submitted_messages_preserve_utf16_pairs_around_word_and_size_limits() {
        for lead in [0, 1, 18, 19, 20, 95, 96, 97] {
            let text = format!("{}🌵{} 🌵中", "x".repeat(lead), "中".repeat(215));
            let lines: Vec<_> = submitted_lines(&text).collect();
            assert_eq!(lines.concat(), text);
            assert!(
                lines
                    .iter()
                    .all(|line| (1..=97).contains(&line.encode_utf16().count()))
            );
        }
        let line = format!("{} {}", "word ".repeat(12), "y".repeat(50));
        assert_eq!(
            submitted_lines(&line).next().unwrap(),
            format!("{} ", "word ".repeat(12))
        );
    }

    #[test]
    fn edit_takes_the_top_row_and_one_slot_until_it_ends() {
        let mut l = list(6, 500);
        for i in 0..6 {
            l.add_message(&post(None, &format!("m{i}"), None, true), 0, &mono);
        }
        assert!(l.add_edit("From A:", WHITE, true));
        assert!(!l.add_edit("From A:", WHITE, true), "refused while editing");
        let texts: Vec<&str> = l.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["m1", "m2", "m3", "m4", "m5"], "AddEdit evicts one");
        assert_eq!(l.messages()[0].y, MESSAGE_LINE_HEIGHT_PX, "rows move down");
        assert_eq!(l.edit_line().unwrap().y, 0);
        // Add_Message counts the edit against the lowered cap and evicts
        // one row per add.
        l.add_message(&post(None, "n", None, true), 0, &mono);
        assert_eq!(l.messages().len(), 5);
        assert_eq!(l.messages()[4].y, 5 * MESSAGE_LINE_HEIGHT_PX);
        assert_eq!(l.input(EditKey::RightClick, &mono), EditInput::Ended);
        assert!(!l.editing());
        assert_eq!(l.messages()[0].y, 0, "rows move back up");
        l.add_message(&post(None, "o", None, true), 0, &mono);
        assert_eq!(l.messages().len(), 6, "cap restored");
    }

    #[test]
    fn edit_is_append_only_and_backspace_stops_at_the_prefix() {
        let mut l = list(6, 500);
        assert_eq!(l.input(EditKey::Unit(0x41), &mono), EditInput::Unchanged);
        l.add_edit("From A:", WHITE, true);
        assert_eq!(typed(&mut l, "hi"), [EditInput::Typed, EditInput::Typed]);
        assert_eq!(l.input(EditKey::Unit(0x09), &mono), EditInput::Unchanged);
        assert_eq!(l.input(EditKey::Other, &mono), EditInput::Unchanged);
        assert_eq!(l.edit_line().unwrap().text, "From A:hi");
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Unchanged);
        assert_eq!(l.edit_line().unwrap().text, "From A:");
        assert_eq!(l.input(EditKey::Enter, &mono), EditInput::Ended, "empty");
        l.add_edit("From A:", WHITE, true);
        typed(&mut l, "go");
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent("go ".into()),
            "Enter appends one space"
        );
        l.add_edit("P:", WHITE, true);
        assert_eq!(l.input(EditKey::Escape, &mono), EditInput::Ended);
    }

    #[test]
    fn a_full_line_is_split_at_the_last_space_after_unit_20() {
        // 97 units fit; the 98th overflows.
        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, true);
        let text = format!("{} {}", "a".repeat(30), "b".repeat(66));
        assert!(typed(&mut l, &text).iter().all(|r| *r == EditInput::Typed));
        assert_eq!(
            l.input(EditKey::Unit(u16::from(b'c')), &mono),
            EditInput::Overflowed(format!("{} ", "a".repeat(30))),
            "the cut includes the space"
        );
        assert_eq!(
            l.edit_line().unwrap().text,
            format!("P:{}c", "b".repeat(66))
        );
        // No break at or after unit 20: a 20-unit chunk.
        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, true);
        typed(&mut l, &"x".repeat(97));
        assert_eq!(
            l.input(EditKey::Unit(u16::from(b'y')), &mono),
            EditInput::Overflowed("x".repeat(20))
        );
        // Overflow off: the unit is refused.
        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, false);
        typed(&mut l, &"x".repeat(97));
        assert_eq!(l.input(EditKey::Unit(0x79), &mono), EditInput::Unchanged);
    }

    #[test]
    fn the_whole_edit_line_must_stay_10_px_inside_the_width() {
        // limit 200 − 10: "P:" + 16 units = 180 px fits, 190 px does not.
        let mut l = list(6, 200);
        l.add_edit("P:", WHITE, false);
        assert!(
            typed(&mut l, &"x".repeat(16))
                .iter()
                .all(|r| *r == EditInput::Typed)
        );
        assert_eq!(l.input(EditKey::Unit(0x78), &mono), EditInput::Unchanged);
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent(format!("{} ", "x".repeat(16)))
        );
    }

    #[test]
    fn a_width_change_drops_the_edit() {
        let mut l = list(6, 500);
        l.add_edit("P:", WHITE, true);
        l.set_view(0, 0, 514);
        assert!(l.editing());
        l.set_view(0, 0, 614);
        assert!(!l.editing());
    }

    #[test]
    fn a_closed_scroll_text_gate_adds_whole_rows() {
        let mut l = list(6, 500);
        l.set_typing(false);
        let o = l.add_message(&post(None, "abc", None, false), 0, &mono);
        assert!(o.play_sound, "the sound does not depend on the gate");
        assert_eq!(l.advance_reveal(100), 0);
        assert_eq!(l.messages()[0].reveal_count(), 0, "drawn whole");
    }

    #[test]
    fn live_progress_notice_updates_in_place_and_clears_immediately() {
        let mut l = list(6, 1_000);
        let p0 = post(None, "Catching up - 0% (00:00 / 05:00)", None, true);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&p0),
            NoticeCadence::LiveProgress { immediate: true },
            100,
            &mono,
        );
        assert_eq!(l.messages().len(), 1);
        assert_eq!(l.messages()[0].text, p0.text);

        // Progress ticks update immediately even inside the 1 s settle window
        // and even once `immediate` drops to false for the final seconds.
        let p99 = post(None, "Catching up - 99% (04:58 / 05:00)", None, true);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&p99),
            NoticeCadence::LiveProgress { immediate: false },
            220,
            &mono,
        );
        assert_eq!(l.messages().len(), 1);
        assert_eq!(l.messages()[0].text, p99.text);

        // Reaching live clears immediately without lingering for NOTICE_SETTLE_MS.
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            None,
            NoticeCadence::Settled,
            260,
            &mono,
        );
        assert!(l.messages().is_empty());

        // Brief non-immediate progress jitter waits NOTICE_SETTLE_MS without
        // resetting its settle timer when the percentage text ticks.
        let j1 = post(None, "Catching up - 95% (05:01 / 05:03)", None, true);
        let j2 = post(None, "Catching up - 96% (05:02 / 05:03)", None, true);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&j1),
            NoticeCadence::LiveProgress { immediate: false },
            1_000,
            &mono,
        );
        assert!(l.messages().is_empty());
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&j2),
            NoticeCadence::LiveProgress { immediate: false },
            1_500,
            &mono,
        );
        assert!(l.messages().is_empty());
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&j2),
            NoticeCadence::LiveProgress { immediate: false },
            2_000,
            &mono,
        );
        assert_eq!(l.messages().len(), 1);
        assert_eq!(l.messages()[0].text, j2.text);

        // Switching from LiveProgress to Settled (e.g. Reconnecting) keeps the
        // 1 s settle hysteresis, while switching back to immediate LiveProgress
        // updates right away.
        let reconnecting = post(None, "Reconnecting...", None, true);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&reconnecting),
            NoticeCadence::Settled,
            2_200,
            &mono,
        );
        assert_eq!(l.messages()[0].text, j2.text);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&reconnecting),
            NoticeCadence::Settled,
            3_200,
            &mono,
        );
        assert_eq!(l.messages()[0].text, reconnecting.text);
        l.show_notice_with_cadence(
            NoticeSlot::Network,
            Some(&p0),
            NoticeCadence::LiveProgress { immediate: true },
            3_250,
            &mono,
        );
        assert_eq!(l.messages()[0].text, p0.text);
    }
}
