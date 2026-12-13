//! Network setup presentation: LAN host BC (005DE520) and guest BD
//! (005E1CA0), WOL host C2 (0078F7F0) and guest C9 (00791B10). The WOL pages
//! are supersets of the LAN ones with the same control ids (resources C2/C9).
//! MatchSession owns admitted participants, options, readiness and map status.
//! This leaf keeps only control interaction and emits commands for that owner.

use crate::util::time::Instant;
use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::lan_shell::LanChatState;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{
    RectPx, SHELL_BASE_H, SHELL_BASE_W, ShellAlign, ShellScale, child_window,
};
use crate::ui::shell::layout::Placer;
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::page::{self as page_nodes, PageEvent};
use crate::ui::skirmish_shell::SkirmishStatics;
use crate::ui::skirmish_shell::game_options;
use vera20k_gui::shell::combobox::ComboPopup;
use vera20k_gui::shell::list::{ListMetrics, ListScrollPart, ShellListGeometry};
use vera20k_gui::shell::trackbar::TrackbarRange;

pub const VISIBLE_SETUP_ROWS: usize = 8;
/// The most rows and headers VERA's roster ([`SetupDialog::modern`]) shows
/// at once ([`roster_page`]), and the controls it numbers by them.
pub const MODERN_SETUP_ROWS: usize = 48;
// VERA-only roster navigation; original dialog/control IDs retain their role.
pub const PREVIOUS_ROWS: u16 = 0x7F00;
pub const NEXT_ROWS: u16 = 0x7F01;
/// VERA-only: the room's Game Options button and its popup's OK.
pub const GAME_OPTIONS: u16 = 0x7F02;
pub const GAME_OPTIONS_OK: u16 = 0x7F03;
/// VERA-only: the missing-map offer's Download and Leave.
pub const MAP_OFFER_DOWNLOAD: u16 = 0x7F04;
pub const MAP_OFFER_LEAVE: u16 = 0x7F05;
/// The offer's text, a static.
pub const MAP_OFFER_BODY: u16 = 0x7F34;
/// The offer's download bar under its text, while the map comes.
pub const MAP_OFFER_PROGRESS: u16 = 0x7F36;
/// VERA-only, in the team bar under the roster: the Teams count and the
/// host's Quick Team Setup and Bulk Seat Actions lists
/// ([`crate::ui::team_tools`]).
pub const TEAM_COUNT: u16 = 0x7F0D;
pub const TEAM_MENU: u16 = 0x7F0E;
pub const SEAT_MENU: u16 = 0x7F0F;
/// VERA-only, the host's, in the team bar: Room size, the most people the
/// room holds, spectators too.
pub const ROOM_SIZE: u16 = 0x7F10;
/// VERA-only, the host's, in the team bar: Auto-ready, shown checked and
/// disabled. Every VERA guest accepts by itself today; the switch that
/// lets the host turn it off is a planned room option.
pub const AUTO_READY: u16 = 0x7F1E;
/// VERA-only, in an online room: Lobby, to the public lobby while the room
/// goes on hidden (docs/en/lobby-protocol.md "Visiting the lobby").
pub const LOBBY: u16 = 0x7F16;
pub const CAMPAIGN_SERIES: u16 = 0x7F17;
pub const CAMPAIGN_STAGE: u16 = 0x7F18;
/// VERA-only combos of the rows past the resource's eight, one block of
/// 0x40 ids per column.
const ROOM_ROW_COMBOS: u16 = 0x7000;
/// VERA's Player list items past gamemd's 0..7: the host moves a seated
/// guest to the spectators, or a spectator into a free seat.
pub const MOVE_TO_SPECTATORS: i32 = 8;
pub const GIVE_SEAT: i32 = 9;
/// VERA-only header rows ([`SetupHeader`]): each one's Join (or Watch)
/// button and the host's Add AI list, by the row on the page.
const TEAM_JOIN: u16 = 0x7140;
const TEAM_ADD_AI: u16 = 0x7180;

/// VERA's room ([`SetupDialog::modern`]): a full-width roster over a bottom
/// chat drawer, in 800x600 pixels, from past the background's frame at the
/// window's left edge to the shell's right panel
/// ([`ShellScale::anchored_right`]). The scrollbar lane sits beside the team
/// frames. The chat log opens above the full-width editor on a press on the
/// chat area or Enter, and closes on a press elsewhere.
const ROOM_MARGIN: i32 = 20;
const ROOM_EDGE_GAP: i32 = 8;
const ROSTER_SCROLL_FRAME_GAP: i32 = 2;
const ROSTER_SCROLL_FRAME_INSET: i32 = 4;
const ROSTER_SCROLL_LANE_W: i32 =
    ROSTER_SCROLL_FRAME_GAP + ROSTER_SCROLL_FRAME_INSET + ListMetrics::RETAIL.scrollbar_w;
/// The room background's frame down its left edge, in its 800-wide art: the
/// room keeps it at its own width where it spreads the background.
pub const ROOM_FRAME_W: i32 = 9;
const ROOM_RIGHT_PANEL_W: i32 = 168;
/// The visible chat panel's resting height: the room reference's 96 px plus a roster row's worth.
const CHAT_LOG_REST_H: i32 = 120;
/// VERA: the open chat drawer's height, about twice the resting panel, so
/// the roster above it stays in view; it never reaches past the roster top.
const CHAT_LOG_OPEN_H: i32 = 230;
/// The Host Screen's chat drawer expands and collapses over this duration.
const CHAT_LOG_EXPANSION_MS: u64 = 240;
/// VERA: the seconds between the host's Start and the match starting.
pub const START_COUNTDOWN_SECS: u64 = 5;
const CHAT_DRAWER_GAP: i32 = 6;
const CHAT_PANEL_GAP: i32 = 8;
const CHAT_INPUT_GAP: i32 = 3;

/// Interpolate the chat drawer's height while keeping its lower edge fixed.
pub fn interpolate_chat_log(rest: RectPx, expanded: RectPx, progress: f32) -> RectPx {
    let t = progress.clamp(0.0, 1.0);
    let height = (rest.h as f32 + (expanded.h - rest.h) as f32 * t).round() as i32;
    RectPx {
        y: rest.y + rest.h - height,
        h: height,
        ..rest
    }
}
/// VERA's roster: the top of its first entry and the bottom of its last,
/// the heights of a player's row and of a header, and its column labels'
/// top and height.
const ROSTER_TOP: i32 = 40;
const ROSTER_BOTTOM: i32 = 551;
const ROSTER_ROW_H: i32 = 26;
/// A row's list faces stand at the game's own face height, one pixel down in
/// the row, so the face and its arrow draw at their authored pixel size.
const ROSTER_ROW_PAD: i32 = 1;
const ROSTER_FACE_H: i32 = vera20k_gui::shell::combobox::COMBO_FACE_H;
const ROSTER_HEADER_H: i32 = 23;
const ROSTER_LABEL_Y: i32 = 14;
const ROSTER_LABEL_H: i32 = 18;
/// The space between one group's box and the next one's.
const ROSTER_GROUP_GAP: i32 = 14;
/// A group's box reaches this far past its entries' left and right edges,
/// and above and below them.
const ROSTER_BOX_MARGIN: (i32, i32) = (5, 3);
/// In a roster row's Side cell face, the side picture's box from the face's
/// left edge, and where the side name starts: the whole emblem-and-flag badge
/// and a 4 px gap. The badge draws at its whole-pixel size inside the box.
pub const SIDE_PICTURE_AT: i32 = 3;
pub const SIDE_PICTURE_W: i32 = 37;
pub const SIDE_PICTURE_TEXT_INSET: i32 = SIDE_PICTURE_AT + SIDE_PICTURE_W + 4;
/// The roster row's rank badge, or its status icon while busy, in the 16 px
/// gutter just left of the Player cell. The ping stands at the Player cell's
/// right end.
pub const ROW_ICON_W: i32 = 16;
/// Where a roster name starts in its Player face: after the rank badge and
/// the ping.
const NAME_INSET: i32 = 5;
pub const ROW_ICON_STEP: i32 = 16;
/// The status, rank and ping slots stand before the Player face, one
/// [`ROW_ICON_W`] plus a pixel apart, ending this far left of it.
const ROW_ICON_PITCH: i32 = ROW_ICON_W + 1;
/// How long one hourglass frame shows, in milliseconds.
pub const HOURGLASS_FRAME_MS: u128 = 500;
/// The roster's entries start this far into its column, which is this much
/// wider than they are: the groups' boxes and, at its right end, a scrollbar
/// when they do not all fit.
const ROSTER_INSET: i32 = 5;
// Leave only a small gutter between Team and the group border. The old
// 34 px reservation left visible dead space and squeezed Player and Side.
const ROSTER_SPARE_W: i32 = 8;
// Keep each team frame two pixels before the reserved scrollbar lane. This
// offset also sets the right-alignment edge for its Join button.
const ROSTER_BOX_RIGHT_EXTRA: i32 = 1;
/// On a window wide enough that each half of the roster's width holds
/// entries this wide (a 16:9 one, with the chat at its least), its groups
/// stand two abreast, their boxes [`ROSTER_GROUP_GAP`] apart.
// A side-by-side team column must retain the tested 800x600 roster width.
// At smaller widths, keep a single roster and use the full width for it.
const ROSTER_PAIR_MIN_W: i32 = 400;
const ROSTER_PAIR_GAP: i32 = 2 * ROSTER_BOX_MARGIN.0 + ROSTER_GROUP_GAP;
/// The roster's entries at their full width, from their left edge: a row's
/// Player, Side, Colour, Start and Team cells, as left edge and width; a
/// header's caption, the host's Add AI and, at the row's right end, its Join:
/// text like the rows', no button art. A narrower column narrows them all
/// ([`RosterColumns`]).
const ROSTER_W: i32 = 751;
// Side takes the width a wider gap used to leave after Team, for its badge and name.
const ROSTER_CELLS: [(i32, i32); 5] = [(52, 202), (258, 244), (506, 74), (584, 74), (662, 74)];
const ROSTER_CAPTION_W: i32 = 240;
const ROSTER_ADD_AI: (i32, i32) = (258, 155);
/// Where a roster row's lists begin: the status, rank and ping slots fill the
/// row's fixed gutter before it, and only the lists narrow with the column.
const ROSTER_ROW_LEFT: i32 = 52;
/// The narrowest list face the game has art for (`combo_face_38`).
const ROSTER_SMALL_LIST_MIN_W: i32 = 38;
/// A group header's Join (or Watch) button: its label plus this padding at
/// each side, at least this wide, this tall, and kept this far inside the
/// group box's right edge (the box reaches [`ROSTER_BOX_MARGIN`].0 past the
/// entries). A label's width is estimated from its letters, since the layout
/// has no font: the button only grows for the longer words.
const ROSTER_JOIN_PAD: i32 = 11;
const ROSTER_JOIN_MIN_W: i32 = 60;
const ROSTER_JOIN_H: i32 = 24;
const ROSTER_JOIN_INSET: i32 = 4;
const ROSTER_JOIN_CHAR_W: i32 = 6;
/// The arrow reserve at a cell's right end, and the gap a roster row keeps
/// between its ping and it.
const COMBO_ARROW_RESERVE: i32 = 20;
/// A list opened from VERA's roster is at least as wide as its widest text,
/// with this margin at each side, and as a colour swatch this wide.
const ROSTER_LIST_MARGIN: i32 = 3;
const ROSTER_SWATCH_LIST_W: i32 = 40;
/// VERA's team bar gives Teams and Room size one row each, followed
/// by a taller row for the host's two lists. Its trackbars are authored at
/// 78% of the shell's size ([`MultiplayerSetupLayout::control_scale`]).
const TEAM_BAR_ROW_H: i32 = 25;
const TEAM_BAR_MENU_ROW_H: i32 = 30;
const TEAM_BAR_INSET: i32 = 8;
const TEAM_BAR_GAP: i32 = 8;
const TEAM_BAR_LABEL: RectPx = RectPx::new(0, 3, 60, 18);
const TEAM_BAR_TRACKBAR: RectPx = RectPx::new(64, 4, 130, 17);
/// The team bar's trackbar window: wider than the room's 129x21 control,
/// its plaque the same, so its rail is longer. It has its own frame
/// (`render::skirmish_shell_chrome::TRACKBAR_FRAMES`).
const TEAM_BAR_TRACKBAR_WINDOW: (i32, i32) = (172, 21);
/// The host's lists at the shell's own size, on a face the shell has art
/// for (`combo_face_150`).
const TEAM_BAR_MENU: RectPx = RectPx::new(0, 3, 132, 24);
/// The host's Auto-ready checkbox and its label, on its own team bar row,
/// starting at the sliders' left edge.
const TEAM_BAR_CHECKBOX: RectPx = RectPx::new(TEAM_BAR_TRACKBAR.x, 4, 130, 17);
/// The chat's log ends here, its edit line under it.
const CHAT_LOG_BOTTOM: i32 = 526;

/// Where VERA's roster's entries stand across its column, in 800x600
/// pixels: [`ROSTER_CELLS`] and a header's parts, narrowed with a column
/// too narrow for [`ROSTER_W`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RosterColumns {
    x: i32,
    w: i32,
    cells: [(i32, i32); 5],
    caption_w: i32,
    add_ai: (i32, i32),
}
impl RosterColumns {
    fn new(column: RectPx) -> Self {
        Self::across(column.x + ROSTER_INSET, column.w - ROSTER_SPARE_W)
    }
    /// Entries `w` wide from `x`.
    fn across(x: i32, w: i32) -> Self {
        // The gutter keeps its width; the lists share what is left.
        let span = ROSTER_W - ROSTER_ROW_LEFT;
        let narrow = |length: i32| length * (w - ROSTER_ROW_LEFT).clamp(0, span) / span;
        let at = |dx: i32| ROSTER_ROW_LEFT + narrow(dx - ROSTER_ROW_LEFT);
        Self {
            x,
            w,
            cells: Self::keep_small_lists(ROSTER_CELLS.map(|(dx, width)| (at(dx), narrow(width)))),
            caption_w: narrow(ROSTER_CAPTION_W),
            add_ai: (at(ROSTER_ADD_AI.0), narrow(ROSTER_ADD_AI.1)),
        }
    }
    /// Colour, Start and Team keep the narrowest list face the game has art
    /// for ([ROSTER_SMALL_LIST_MIN_W]); Side gives up the width they need.
    fn keep_small_lists(mut cells: [(i32, i32); 5]) -> [(i32, i32); 5] {
        let short = (ROSTER_SMALL_LIST_MIN_W - cells[SetupColumn::Team as usize].1).max(0);
        for (moved, column) in [SetupColumn::Color, SetupColumn::Start, SetupColumn::Team]
            .into_iter()
            .enumerate()
        {
            let cell = &mut cells[column as usize];
            cell.0 -= short * (3 - moved as i32);
            cell.1 += short;
        }
        cells[SetupColumn::Country as usize].1 -= 3 * short;
        cells
    }
    /// A header's Join button: its label plus a pad at each side, at least
    /// [`ROSTER_JOIN_MIN_W`]. The label estimate does not shrink with the
    /// column: the word still has to fit the button.
    fn join_w(self, label: Option<&str>) -> i32 {
        let text = label.map_or(0, |label| label.chars().count() as i32 * ROSTER_JOIN_CHAR_W);
        (text + 2 * ROSTER_JOIN_PAD).max(ROSTER_JOIN_MIN_W)
    }
    fn half_w(self) -> i32 {
        (self.w - ROSTER_PAIR_GAP) / 2
    }
    /// Whether the roster's groups stand two abreast here.
    fn pairs(self) -> bool {
        self.half_w() >= ROSTER_PAIR_MIN_W
    }
    /// The entries of `span`: the whole width, or one half of it.
    fn span(self, span: RosterSpan) -> Self {
        let half = self.half_w();
        match span {
            RosterSpan::Full => self,
            RosterSpan::Left => Self::across(self.x, half),
            RosterSpan::Right => Self::across(self.x + self.w - half, half),
        }
    }
    /// The column labels over the cells, each in its own cell's band,
    /// left-aligned over its field. A word wider than its cell is squeezed
    /// by the text paint (only as far as it must be).
    fn labels(self, scale: ShellScale) -> impl Iterator<Item = (&'static str, RectPx)> {
        [
            "GUI:Players",
            "GUI:Side",
            "GUI:Color",
            "GUI:StartPosition",
            "GUI:Team",
        ]
        .into_iter()
        .zip(self.cells)
        .map(move |(key, (dx, w))| {
            let label = RectPx::new(self.x + dx, ROSTER_LABEL_Y, w, ROSTER_LABEL_H);
            (key, scale.scale_rect(label))
        })
    }
}
/// The roster's text, as a share of the shell's own size.
pub const ROSTER_TEXT_SCALE: f32 = 0.975;

/// Whether a press on an enabled cell of VERA's roster opens its list: it
/// has something else to choose.
pub fn roster_cell_opens(combo: &SetupCombo) -> bool {
    combo.choices.len() > 1
}

/// The ping bars' level of a round trip: 4 under 80 ms, 3 under 150, 2 under
/// 250, 1 slower, and 0 (all grey) when it is unknown.
pub fn ping_level(ms: Option<u16>) -> u8 {
    match ms {
        Some(ms) if ms < 80 => 4,
        Some(ms) if ms < 150 => 3,
        Some(ms) if ms < 250 => 2,
        Some(_) => 1,
        None => 0,
    }
}

/// Whether VERA's roster draws a list face on a cell: one that opens its
/// list, and the team bar's and a campaign's lists, which always have one.
pub fn roster_cell_faced(view: &SetupView, combo: &SetupCombo) -> bool {
    // Roster cells with one available choice stay plain; otherwise the face
    // communicates that the value can be changed. Disabled lists retain a
    // face so their disabled state remains visible.
    (SetupColumn::decode(combo.id).is_some() && roster_cell_opens(combo))
        || matches!(
            combo.id,
            TEAM_MENU | SEAT_MENU | CAMPAIGN_SERIES | CAMPAIGN_STAGE
        )
        || (view.enabled(combo.id) && roster_cell_opens(combo))
}

/// One entry of VERA's roster: a player's row, or a header over a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosterItem {
    Row,
    /// An unoccupied team-box line: it has a frame but no player badge.
    Blank,
    Header(SetupGroup),
}

/// Which part of VERA's roster's width an entry takes: all of it, or where
/// its groups stand two abreast ([`RosterFrame::pairs`]), one half.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosterSpan {
    Full,
    Left,
    Right,
}

/// Where an entry of VERA's roster stands: which entry, its top at 800x600,
/// and its part of the roster's width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RosterPlace {
    pub item: usize,
    pub y: i32,
    pub header: bool,
    pub blank: bool,
    pub first_in_group: bool,
    pub last_in_group: bool,
    pub span: RosterSpan,
}

/// The framed Side cells have a smaller visible interior than their row
/// rectangles. Center the emblem's visible art in that interior: outer rows
/// clear the group's top/bottom frame, while middle rows clear both shared
/// frame lines. Offsets are in the roster's authored 800x600 coordinates.
fn side_picture_vertical_offset(place: &RosterPlace) -> i32 {
    // Every row's Side face is the same list face, so its picture sits the
    // same 2 px down in each: the first and last row of a group used to sit
    // 1 px higher and lower, which pushed their pictures over the face's
    // top and bottom edges.
    if place.header || place.blank { 0 } else { 1 }
}

/// Where VERA's roster's entries fit: above `bottom` (800x600 pixels: over
/// the team bar in a room with one), and whether the window is wide enough
/// for its groups to stand two abreast
/// ([`MultiplayerSetupLayout::roster_frame`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RosterFrame {
    pub bottom: i32,
    pub pairs: bool,
}

/// A line of VERA's roster: one entry across it, or, where its groups stand
/// two abreast, a group's entry on each half, either missing beside a
/// longer group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RosterLine {
    entries: [Option<usize>; 2],
    paired: bool,
    header: bool,
}
impl RosterLine {
    fn height(self) -> i32 {
        if self.header {
            ROSTER_HEADER_H
        } else {
            ROSTER_ROW_H
        }
    }
    fn first(self) -> Option<usize> {
        self.entries.into_iter().flatten().next()
    }
    fn places(self, y: i32, items: &[RosterItem]) -> impl Iterator<Item = RosterPlace> + '_ {
        let spans = if self.paired {
            [RosterSpan::Left, RosterSpan::Right]
        } else {
            [RosterSpan::Full; 2]
        };
        self.entries
            .into_iter()
            .zip(spans)
            .filter_map(move |(item, span)| {
                let item = item?;
                let blank = matches!(items[item], RosterItem::Blank);
                let start = items[..item]
                    .iter()
                    .rposition(|item| matches!(item, RosterItem::Header(_)))
                    .map_or(0, |header| header + 1);
                let end = items[item + 1..]
                    .iter()
                    .position(|item| matches!(item, RosterItem::Header(_)))
                    .map_or(items.len(), |next| item + 1 + next);
                let real_rows: Vec<usize> = (start..end)
                    .filter(|&index| items[index] == RosterItem::Row)
                    .collect();
                Some(RosterPlace {
                    item,
                    y,
                    header: self.header,
                    blank,
                    first_in_group: !blank && real_rows.first() == Some(&item),
                    last_in_group: !blank && real_rows.last() == Some(&item),
                    span,
                })
            })
    }
}

/// VERA's roster's lines: with `pairs` and two groups or more, each group
/// beside the next, the first on the left half, in pairs down the roster
/// (Teams A and B, then C and D); otherwise one entry a line.
fn roster_lines(items: &[RosterItem], pairs: bool) -> Vec<RosterLine> {
    let line = |index: usize| RosterLine {
        entries: [Some(index), None],
        paired: false,
        header: matches!(items[index], RosterItem::Header(_)),
    };
    let starts: Vec<usize> = (0..items.len())
        .filter(|&index| matches!(items[index], RosterItem::Header(_)))
        .collect();
    if !pairs || starts.len() < 2 {
        return (0..items.len()).map(line).collect();
    }
    // Rows before the first header stand alone; each group runs from its
    // header to the next one.
    let groups: Vec<std::ops::Range<usize>> = starts
        .iter()
        .zip(starts[1..].iter().chain([&items.len()]))
        .map(|(&start, &end)| start..end)
        .collect();
    let mut lines: Vec<RosterLine> = (0..starts[0]).map(line).collect();
    for pair in groups.chunks(2) {
        let (left, right) = (&pair[0], pair.get(1));
        let len = right.map_or(0, |group| group.len()).max(left.len());
        lines.extend((0..len).map(|k| {
            let at = |group: &std::ops::Range<usize>| {
                Some(group.start + k).filter(|i| group.contains(i))
            };
            RosterLine {
                entries: [at(left), right.and_then(at)],
                paired: true,
                header: k == 0,
            }
        }));
    }
    lines
}

/// The entries VERA's roster shows from entry `top` down, until a line no
/// longer fits above the frame's bottom. When `top` is a player under a
/// header above it, that header stays pinned first, so the group keeps its
/// caption and Join. A header under another group leaves
/// [`ROSTER_GROUP_GAP`] between their boxes, and none stands at the foot
/// without its first row.
pub fn roster_page(items: &[RosterItem], top: usize, frame: RosterFrame) -> Vec<RosterPlace> {
    let lines = roster_lines(items, frame.pairs);
    let top = lines
        .iter()
        .position(|line| line.entries.contains(&Some(top)))
        .unwrap_or(lines.len());
    lines_page(&lines, top, frame.bottom, items)
}
fn lines_page(
    lines: &[RosterLine],
    top: usize,
    bottom: i32,
    items: &[RosterItem],
) -> Vec<RosterPlace> {
    let pinned = lines
        .get(top)
        .filter(|line| !line.header)
        .and_then(|_| lines[..top].iter().rposition(|line| line.header));
    let mut places = Vec::new();
    let mut y = ROSTER_TOP;
    for index in pinned.into_iter().chain(top..lines.len()) {
        let line = lines[index];
        if line.header && y > ROSTER_TOP {
            y += ROSTER_GROUP_GAP;
        }
        let first_row = if line.header && lines.get(index + 1).is_some_and(|next| !next.header) {
            ROSTER_ROW_H
        } else {
            0
        };
        let count = line.entries.iter().flatten().count();
        if y + line.height() + first_row > bottom || places.len() + count > MODERN_SETUP_ROWS {
            break;
        }
        places.extend(line.places(y, items));
        y += line.height();
    }
    places
}

/// Where VERA's roster scrolls: the entries it can show first ([`roster_page`]'s
/// `top`), and the first of them from which every line to the last shows.
/// Each line of players' rows is one, its headers pinned over it; a header
/// only when no row is under it, as it would show the same as its first
/// row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterScroll {
    pub stops: Vec<usize>,
    pub max_top: usize,
}
pub fn roster_scroll(items: &[RosterItem], frame: RosterFrame) -> RosterScroll {
    let lines = roster_lines(items, frame.pairs);
    let tops: Vec<usize> = (0..lines.len())
        .filter(|&index| {
            !lines[index].header || lines.get(index + 1).is_none_or(|next| next.header)
        })
        .collect();
    let last = lines.last().copied();
    let max_top = tops
        .iter()
        .position(|&top| {
            lines_page(&lines, top, frame.bottom, items)
                .last()
                .is_some_and(|place| {
                    last.is_some_and(|line| line.entries.contains(&Some(place.item)))
                })
        })
        .unwrap_or(0);
    let stops = tops.iter().filter_map(|&top| lines[top].first()).collect();
    RosterScroll { stops, max_top }
}

/// The Join button of the header on page row `row`.
pub fn team_join(row: usize) -> u16 {
    TEAM_JOIN + row as u16
}
/// The host's Add AI list on the header on page row `row`.
pub fn team_add_ai(row: usize) -> u16 {
    TEAM_ADD_AI + row as u16
}
fn page_row(id: u16, first: u16) -> Option<usize> {
    id.checked_sub(first)
        .map(usize::from)
        .filter(|row| *row < MODERN_SETUP_ROWS)
}
/// The page row of a header's Join button.
pub fn team_join_row(id: u16) -> Option<usize> {
    page_row(id, TEAM_JOIN)
}
/// The page row of a header's Add AI list.
pub fn team_add_ai_row(id: u16) -> Option<usize> {
    page_row(id, TEAM_ADD_AI)
}
pub const START: u16 = 0x588;
pub const ACCEPT: u16 = 0x59F;
pub const BACK: u16 = 2;
pub const CHOOSE_MAP: u16 = 0x5AA;
pub const CHAT: u16 = 0x540;
pub const CHAT_LOG: u16 = 0x53F;
pub const SPEED: u16 = 0x529;
pub const CREDITS: u16 = 0x402;
pub const UNITS: u16 = 0x54F;
pub const DIFFICULTY: u16 = 0x732;
pub const CHECKBOXES: [u16; 5] = [0x54E, 0x3E8, 0x54D, 0x69A, 0x69D];
/// VERA-only checkboxes its Game Options adds under the native five.
pub const BRIDGES: u16 = 0x7F06;
pub const ALLYING: u16 = 0x7F07;
pub const NO_YURI: u16 = 0x7F08;
pub const NO_FRANCE: u16 = 0x7F09;
pub const NO_SPY: u16 = 0x7F0A;
pub const NO_STOLEN_TECH: u16 = 0x7F0B;
/// The room's Terrain Deformation ([`HostRules`](crate::skirmish_launch::HostRules)).
pub const TERRAIN_DEFORMATION: u16 = 0x7F12;
/// The room's Building Production Queue ([`HostRules`](crate::skirmish_launch::HostRules)).
pub const BUILDING_QUEUE: u16 = 0x7F13;
/// The room's Fix Original Gameplay Bugs ([`HostRules`](crate::skirmish_launch::HostRules)).
pub const FIX_ORIGINAL_BUGS: u16 = 0x7F1C;
pub const VERA_PATHFINDING: u16 = 0x7F1D;
/// The room's Superweapon Limit, a trackbar in VERA's Game Options only
/// ([`HostRules`](crate::skirmish_launch::HostRules)).
pub const SUPERWEAPON_LIMIT: u16 = 0x7F14;
/// The room's Tech Level, a trackbar in VERA's Game Options only; C2's proc
/// reads no tech level from its dialog.
pub const TECH_LEVEL: u16 = 0x7F15;
/// Game Options' button to its other page.
pub const GAME_OPTIONS_PAGE: u16 = 0x7F19;
/// Four session checkboxes C2's proc (`Dialog0xC2__DlgProc`, 0x0078F7F0)
/// handles though YR's room shows none of them: Bases (`0x0078FA51`), Fog of
/// War (`0x0078FC07`), Multi-Engineer (`0x0078FB2B`) and Harvester Truce
/// (`0x0078FBBB`). VERA's Game Options shows them beside the native five,
/// with VERA's own No Harvester Auto-Attack under Harvester Truce.
pub const BASES: u16 = 0x54B;
pub const FOG_OF_WAR: u16 = 0x599;
pub const MULTI_ENGINEER: u16 = 0x551;
pub const HARVESTER_TRUCE: u16 = 0x596;
pub const NO_HARVESTER_AUTO_ATTACK: u16 = 0x7F11;
pub const SESSION_CHECKBOXES: [u16; 5] = [
    BASES,
    FOG_OF_WAR,
    MULTI_ENGINEER,
    HARVESTER_TRUCE,
    NO_HARVESTER_AUTO_ATTACK,
];
/// Their labels in VERA's language files, as Skirmish's Game Options has them.
pub const SESSION_CHECKBOX_LABELS: [&str; 5] = {
    use crate::ui::skirmish_shell::game_options as labels;
    [
        labels::BASES_LABEL,
        labels::FOG_OF_WAR_LABEL,
        labels::MULTI_ENGINEER_LABEL,
        labels::HARVESTER_TRUCE_LABEL,
        labels::NO_HARVESTER_AUTO_ATTACK_LABEL,
    ]
};
pub const ROOM_CHECKBOXES: [u16; 9] = [
    BRIDGES,
    ALLYING,
    NO_YURI,
    NO_FRANCE,
    NO_SPY,
    NO_STOLEN_TECH,
    TERRAIN_DEFORMATION,
    BUILDING_QUEUE,
    FIX_ORIGINAL_BUGS,
];
/// Their labels in VERA's language files; the retail string table has none
/// for them.
pub const ROOM_CHECKBOX_LABELS: [&str; 9] = [
    "VERA:DestroyableBridges",
    "VERA:InGameAllying",
    "VERA:NoYuri",
    "VERA:NoFrance",
    "VERA:NoSpy",
    "VERA:NoStolenTech",
    "VERA:TerrainDeformation",
    "VERA:BuildingProductionQueue",
    crate::ui::skirmish_shell::game_options::FIX_ORIGINAL_BUGS_LABEL,
];
/// The trackbars VERA's room moves into Game Options; Difficulty stays.
pub const OPTION_TRACKBARS: [u16; 3] = [SPEED, CREDITS, UNITS];
/// The statics captioning [`OPTION_TRACKBARS`], [`SUPERWEAPON_LIMIT`] and
/// [`TECH_LEVEL`].
pub const OPTION_CAPTIONS: [u16; 3] = [0x7F30, 0x7F31, 0x7F32];
pub const SUPERWEAPON_LIMIT_CAPTION: u16 = 0x7F33;
pub const TECH_LEVEL_CAPTION: u16 = 0x7F35;
/// [`CHECKBOXES`]' captions.
const CHECKBOX_LABELS: [&str; 5] = [
    "GUI:ShortGame",
    "GUI:MCVRepacks",
    "GUI:CratesAppear",
    "GUI:SuperWeaponsAllowed",
    "GUI:BuildOffAlly",
];
pub const COUNTRIES: [u16; 8] = [0x6A1, 0x510, 0x513, 0x51E, 0x514, 0x51F, 0x520, 0x521];
pub const COLORS: [u16; 8] = [0x6A2, 0x522, 0x523, 0x524, 0x525, 0x526, 0x527, 0x528];
pub const STARTS: [u16; 8] = [0x6A3, 0x6A4, 0x6A5, 0x6A6, 0x6A7, 0x6A8, 0x6AA, 0x6AB];
/// WOL-only C2/C9 controls: Page (modal 0xCF) and the emote button.
pub const PAGE: u16 = 0x5C2;
pub const EMOTE: u16 = 0x3ED;
/// The map thumbnail.
pub const MAP_PREVIEW: u16 = 0x468;

/// The service whose setup dialog this is. Every shared helper keeps one
/// code path and branches on GameMode 3/4 like the native helpers do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupFlavor {
    Lan,
    Wol,
}

/// One of the four setup dialogs: BC/BD (LAN) or C2/C9 (WOL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SetupDialog {
    pub host: bool,
    pub flavor: SetupFlavor,
    /// VERA's game room: a guest's game accepts the host's settings by
    /// itself, so BD and C9 have no Accept button, and C2 and C9 have no
    /// Page (chat's `TXT_PAGE_COMMAND` still pages). Speed, credits, units
    /// and the checkboxes move into a Game Options popup, and the roster
    /// lists its players as small plain rows in two columns
    /// ([`roster_page`]), each cell opening its list when pressed. Native
    /// diagnostics keep the original dialogs.
    pub modern: bool,
}
impl SetupDialog {
    pub const fn page(self) -> &'static MenuPageSpec {
        match (self.flavor, self.host) {
            (SetupFlavor::Lan, true) if self.modern => &MODERN_HOST_PAGE,
            (SetupFlavor::Lan, true) => &HOST_PAGE,
            (SetupFlavor::Lan, false) if self.modern => &MODERN_GUEST_PAGE,
            (SetupFlavor::Lan, false) => &GUEST_PAGE,
            (SetupFlavor::Wol, true) if self.modern => &MODERN_WOL_HOST_PAGE,
            (SetupFlavor::Wol, true) => &WOL_HOST_PAGE,
            (SetupFlavor::Wol, false) if self.modern => &MODERN_WOL_GUEST_PAGE,
            (SetupFlavor::Wol, false) => &WOL_GUEST_PAGE,
        }
    }
    pub const fn wol(self) -> bool {
        matches!(self.flavor, SetupFlavor::Wol)
    }
    /// VERA's room captions BC's map button "Choose Map": retail's
    /// `GUI:ChooseMap` text, "Customize Battle", reads as the game settings
    /// the room keeps under Game Options. The caption's label in VERA's
    /// language files; `None` keeps the CSF caption.
    pub fn button_label(self, id: u16) -> Option<&'static str> {
        match id {
            CHOOSE_MAP if self.modern => Some("VERA:ChooseMap"),
            _ => None,
        }
    }
    /// Rows one roster page shows; at most, in VERA's room.
    pub const fn rows_per_page(self) -> usize {
        if self.modern {
            MODERN_SETUP_ROWS
        } else {
            VISIBLE_SETUP_ROWS
        }
    }
}

pub const HOST_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0xBC),
    title_key: "GUI:HostScreen",
    stacked: &[
        MenuPageButtonSpec::new(START, 147, "GUI:StartGame", "STT:HostButtonGo"),
        MenuPageButtonSpec::new(CHOOSE_MAP, 176, "GUI:ChooseMap", "STT:HostButtonChooseMap"),
    ],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:HostButtonBack"),
};
pub const GUEST_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0xBD),
    title_key: "GUI:JoinScreen",
    stacked: &[MenuPageButtonSpec::new(
        ACCEPT,
        149,
        "GUI:Accept",
        "STT:GuestButtonAccept",
    )],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:GuestButtonBack"),
};

const WOL_BACK: MenuPageButtonSpec =
    MenuPageButtonSpec::new(BACK, 257, "GUI:Back", "STT:WOLNewGameCancel");
pub const WOL_HOST_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0xC2),
    title_key: "GUI:HostScreen",
    stacked: &[
        MenuPageButtonSpec::new(START, 156, "GUI:StartGame", "STT:HostButtonGo"),
        MenuPageButtonSpec::new(CHOOSE_MAP, 183, "GUI:ChooseMap", "STT:HostButtonChooseMap"),
        MenuPageButtonSpec::new(PAGE, 210, "GUI:PageButton", "STT:WOLPageButton"),
    ],
    back: WOL_BACK,
};
pub const WOL_GUEST_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0xC9),
    title_key: "GUI:JoinScreen",
    stacked: &[
        MenuPageButtonSpec::new(ACCEPT, 156, "GUI:Accept", "STT:GuestButtonAccept"),
        MenuPageButtonSpec::new(PAGE, 183, "GUI:PageButton", "STT:WOLPageButton"),
    ],
    back: WOL_BACK,
};
/// VERA's game room ([`SetupDialog::modern`]): Game Options takes a guest's
/// Accept place; a host keeps Choose Map under Start Game, and Game Options
/// takes the place under it, C2's Page place on WOL.
const GAME_OPTIONS_BUTTON: MenuPageButtonSpec =
    MenuPageButtonSpec::new(GAME_OPTIONS, 0, "GUI:GameOptions", "");
const MODERN_HOST_PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[
        HOST_PAGE.stacked[0],
        HOST_PAGE.stacked[1],
        GAME_OPTIONS_BUTTON.at(2 * HOST_PAGE.stacked[1].dlu_top - HOST_PAGE.stacked[0].dlu_top),
    ],
    ..HOST_PAGE
};
const MODERN_GUEST_PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[GAME_OPTIONS_BUTTON.at(GUEST_PAGE.stacked[0].dlu_top)],
    ..GUEST_PAGE
};
const LOBBY_BUTTON: MenuPageButtonSpec = MenuPageButtonSpec::new(LOBBY, 0, "VERA:Lobby", "");
/// VERA's online room adds Lobby under its other buttons.
const MODERN_WOL_GUEST_PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[
        GAME_OPTIONS_BUTTON.at(WOL_GUEST_PAGE.stacked[0].dlu_top),
        LOBBY_BUTTON.at(WOL_GUEST_PAGE.stacked[1].dlu_top),
    ],
    ..WOL_GUEST_PAGE
};
const MODERN_WOL_HOST_PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[
        WOL_HOST_PAGE.stacked[0],
        WOL_HOST_PAGE.stacked[1],
        GAME_OPTIONS_BUTTON.at(WOL_HOST_PAGE.stacked[2].dlu_top),
        LOBBY_BUTTON.at(2 * WOL_HOST_PAGE.stacked[2].dlu_top - WOL_HOST_PAGE.stacked[1].dlu_top),
    ],
    ..WOL_HOST_PAGE
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupColumn {
    Player,
    Country,
    Color,
    Start,
    Team,
}
impl SetupColumn {
    pub const ALL: [Self; 5] = [
        Self::Player,
        Self::Country,
        Self::Color,
        Self::Start,
        Self::Team,
    ];
    pub fn control(self, row: usize) -> u16 {
        if row >= VISIBLE_SETUP_ROWS {
            return ROOM_ROW_COMBOS + self as u16 * 0x40 + row as u16;
        }
        match self {
            Self::Player => 0x411 + row as u16,
            Self::Country => COUNTRIES[row],
            Self::Color => COLORS[row],
            Self::Start => STARTS[row],
            Self::Team => 0x76D + row as u16,
        }
    }
    pub fn decode(control: u16) -> Option<(Self, usize)> {
        Self::ALL.into_iter().find_map(|column| {
            (0..MODERN_SETUP_ROWS)
                .find(|row| column.control(*row) == control)
                .map(|row| (column, row))
        })
    }
    /// Explicit 4DE overrides from shared setup initialization4E37D0 etc.
    pub fn visible_rows(self) -> usize {
        match self {
            Self::Country => 7,
            Self::Color | Self::Start | Self::Team => 9,
            Self::Player => 3,
        }
    }
}

/// Read-only control projection, rebuilt from the session; native item-data is
/// passed back unchanged so the session owner can validate a requested mutation.
#[derive(Debug, Clone)]
pub struct SetupChoice {
    pub value: i32,
    pub text: String,
    pub swatch: Option<usize>,
    /// Listed grey, and picking it does nothing: a team bar menu's item
    /// that cannot be had now.
    pub greyed: bool,
}
#[derive(Debug, Clone)]
pub struct SetupCombo {
    pub id: u16,
    /// Session row displayed by this resource control, independent of its page.
    pub row: u8,
    pub enabled: bool,
    pub visible: bool,
    pub selected: Option<usize>,
    pub choices: Vec<SetupChoice>,
    /// In VERA's roster, the least width its list opens at, in 800x600
    /// pixels ([`roster_list_width`]).
    pub list_w: i32,
}
/// The least width, in 800x600 pixels, VERA's roster opens a list of
/// `choices` at: its widest text at the roster's size, which `width`
/// measures in the shell font, or its colour swatches.
pub fn roster_list_width(choices: &[SetupChoice], width: impl Fn(&str) -> u32) -> i32 {
    choices
        .iter()
        .map(|choice| match choice.swatch {
            Some(_) => ROSTER_SWATCH_LIST_W,
            None => {
                (width(&choice.text) as f32 * ROSTER_TEXT_SCALE).ceil() as i32
                    + 2 * ROSTER_LIST_MARGIN
            }
        })
        .max()
        .unwrap_or(0)
}
#[derive(Debug, Clone)]
pub struct SetupTrackbar {
    pub id: u16,
    pub value: i32,
    pub range: TrackbarRange,
    pub enabled: bool,
    pub visible: bool,
}
impl SetupTrackbar {
    /// Its range as its window holds it: Co-op5C21D0 sends7324AC(0), so
    /// Difficulty runs with no value-plaque reserve; ordinary options retain
    /// the49-pixel plaque.
    pub fn window_range(&self) -> TrackbarRange {
        self.range.with_plaque(self.id != DIFFICULTY)
    }
}

#[derive(Debug, Clone)]
pub struct SetupRowIcon {
    pub country: Option<String>,
    pub host: bool,
    pub accepted: bool,
    /// VERA's online room: the player's badge
    /// ([`crate::ui::wol_lobby::badge`]), drawn in the left gutter beside
    /// their name ([`MultiplayerSetupLayout::badge_rect`]) unless busy.
    pub badge: Option<&'static str>,
    /// What keeps the player away from the room, from the server: the
    /// hourglass in the shared left-gutter icon slot and the state in the bottom bar. `None`
    /// when the server sends nothing, and nothing shows.
    pub busy: Option<RoomBusy>,
    /// This row belongs to a computer player. Latency bars are for human
    /// room members only, even if a server supplies a ping value for the slot.
    pub ai: bool,
    /// The player's round-trip time in milliseconds, from the server; the
    /// ping picture and the bottom bar. `None` when unknown.
    pub ping_ms: Option<u16>,
    /// The player's WOL locale, for the country flag and its name in the
    /// bottom bar, when the room shows country flags.
    pub locale: Option<i32>,
    /// The local player's own row, which VERA's roster marks.
    pub local: bool,
}

/// Why a room member is not in the room, as the server reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomBusy {
    /// Still on the score screen of the last match.
    ScoreScreen,
    /// Coming back into the room.
    Joining,
    /// Getting the room's map.
    MapDownload,
    /// Playing another match.
    InMatch,
}
impl RoomBusy {
    /// The VERA text of the state, as the bottom bar words it.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::ScoreScreen => "VERA:RoomBusyScoreScreen",
            Self::Joining => "VERA:RoomBusyJoining",
            Self::MapDownload => "VERA:RoomBusyMapDownload",
            Self::InMatch => "VERA:RoomBusyInMatch",
        }
    }
}

/// The rows a header row of VERA's room starts, in a mode with teams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupGroup {
    /// The players on one team, by its number (0 is Team A).
    Team(u8),
    /// Every seated player of a room with Teams Off, in one box without a
    /// caption.
    Players,
    /// The players on no team, in an older host's room with Teams set.
    NoTeam,
    /// The host's closed seats, over the Add slot row that opens one again.
    ClosedSeats,
    Spectators,
}

/// A header row of VERA's room: its caption in the Player column, then a
/// Join button (Watch on the spectators' header) and, for the host, an Add
/// AI list among the combos.
#[derive(Debug, Clone)]
pub struct SetupHeader {
    pub group: SetupGroup,
    /// Chosen swatches of every player on this team, including rows offscreen.
    pub member_colors: Vec<u8>,
    pub caption: String,
    /// The button's caption; `None` shows no button.
    pub join: Option<String>,
    /// The bottom bar's help while the pointer is on the button.
    pub join_help: Option<String>,
    pub join_enabled: bool,
}

/// A roster row the host of VERA's room may drag to another box: a
/// person's or an AI's, and the box it stands in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragRow {
    pub row: u8,
    pub group: SetupGroup,
    /// Whether it may go to the spectators: a guest's, not the host's own or
    /// an AI's.
    pub may_watch: bool,
}

/// The host's drag of a roster row, as the room's widgets hold it
/// ([`row_drag`]): pressed on `row`, carried once the pointer leaves the
/// press by [`ROW_DRAG_START`], over the box whose header is page row
/// `target` when that box takes the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowDrag {
    pub row: u8,
    pub at: (i32, i32),
    pub carrying: bool,
    pub target: Option<usize>,
}
/// How far, in window pixels, the pointer moves before a pressed row is
/// carried; a shorter press stays a click on its cell (the cells'
/// `DragThreshold`).
const ROW_DRAG_START: i32 = 6;
/// VERA's roster's group boxes, a row's drop targets: the box whose header
/// is page row `row` is `GROUP_BOX + row`.
pub const GROUP_BOX: u16 = 0x7F40;

/// The room's own texts, boxes and pictures, statics that take no pointer
/// ([`page_spec`]), each painted from its node; the per-row ones are
/// `first + row` of page row `row`. The column labels over the cells
/// (`COLUMN_LABEL + index` of [`MultiplayerSetupLayout::labels`]).
pub const COLUMN_LABEL: u16 = 0x7F80;
/// "Players 1-8 of 12" between Previous and Next.
pub const ROSTER_PAGE_LINE: u16 = 0x7F8A;
/// VERA's team bar's box and its trackbars' captions.
pub const TEAM_BAR_BOX: u16 = 0x7F8B;
pub const TEAMS_CAPTION: u16 = 0x7F8C;
pub const ROOM_SIZE_CAPTION: u16 = 0x7F8D;
/// A cooperative map's description, and the Difficulty trackbar's three
/// words (`DIFFICULTY_LABEL + 0..3`).
pub const COOPERATIVE_TEXT: u16 = 0x7F8E;
pub const DIFFICULTY_LABEL: u16 = 0x7F90;
/// The panels that hold them, painted whole: the column labels, the
/// roster's headers (caption and Join per row), the local player's band,
/// the rows' pictures, and the cooperative texts.
pub const ROOM_LABELS: u16 = 0x7F93;
pub const ROOM_HEADERS: u16 = 0x7F94;
pub const ROOM_BANDS: u16 = 0x7F95;
pub const ROOM_ICONS: u16 = 0x7F96;
pub const ROOM_NOTES: u16 = 0x7F97;
pub const ROOM_BOXES: u16 = 0x7F98;
pub const ROOM_TEAM_BAR: u16 = 0x7F99;
/// A roster header's caption, over its Player cell.
pub const HEADER_CAPTION: u16 = 0x7200;
/// A roster header's Join (or Watch) caption, at its band's right end.
pub const JOIN_CAPTION: u16 = 0x7240;
/// The dark band behind the local player's roster row.
pub const OWN_ROW: u16 = 0x7280;
/// A player's badge in front of their name (VERA's online room).
pub const BADGE: u16 = 0x72C0;
/// gamemd's rooms: a row's country flag and its host or accepted icon.
pub const ROW_FLAG: u16 = 0x7300;
pub const ROW_STATUS: u16 = 0x7340;
/// VERA's roster: a row's ping at the right end of its name.
pub const ROW_PING: u16 = 0x7380;
/// VERA's roster: a row's country flag, from the member's locale, in the
/// flag slot after the rank badge (only while the room shows flags).
pub const ROW_COUNTRY: u16 = 0x73C0;
/// The Difficulty trackbar's words and where they stand (800x600).
const DIFFICULTY_WORDS: [(&str, i32); 3] =
    [("TXT_Easy", 170), ("TXT_Normal", 295), ("TXT_Hard", 430)];

/// The page row of the per-row painted node `id` in the family `first`.
pub fn painted_row(id: u16, first: u16) -> Option<usize> {
    page_row(id, first)
}

/// A page of VERA's Game Options box over the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoomBox {
    /// Game Options: the match options gamemd's room keeps.
    #[default]
    GameOptions,
    /// Its second page: VERA's own rules and bans.
    MoreOptions,
}

impl RoomBox {
    /// The Game Options page [`GAME_OPTIONS_PAGE`] turns to.
    pub fn other_page(self) -> Self {
        match self {
            Self::GameOptions => Self::MoreOptions,
            Self::MoreOptions => Self::GameOptions,
        }
    }
    /// [`GAME_OPTIONS_PAGE`]'s caption: the page it turns to.
    pub fn page_button_label(self) -> &'static str {
        match self {
            Self::GameOptions => "VERA:MoreOptions",
            Self::MoreOptions => "VERA:MainOptions",
        }
    }
}

/// The options a Game Options page holds, besides its page button and OK.
pub fn game_options_controls(page: RoomBox) -> Vec<u16> {
    match page {
        RoomBox::GameOptions => CHECKBOXES
            .into_iter()
            .chain(SESSION_CHECKBOXES)
            .chain(OPTION_TRACKBARS)
            .chain([TECH_LEVEL, VERA_PATHFINDING])
            .collect(),
        RoomBox::MoreOptions => ROOM_CHECKBOXES
            .into_iter()
            .chain([SUPERWEAPON_LIMIT])
            .collect(),
    }
}

/// Whether control `id` of the Game Options box shows on `page`: the
/// page's options with their captions, the page button and OK. A campaign
/// room's box holds only its speed (no page button).
fn on_game_options_page(view: &SetupView, page: RoomBox, id: u16) -> bool {
    if view.campaign {
        return matches!(id, SPEED | GAME_OPTIONS_OK) || id == OPTION_CAPTIONS[0];
    }
    if let Some(index) = OPTION_CAPTIONS.iter().position(|caption| *caption == id) {
        return page == RoomBox::GameOptions && view.trackbar_shows(OPTION_TRACKBARS[index]);
    }
    match id {
        GAME_OPTIONS_OK | GAME_OPTIONS_PAGE => true,
        TECH_LEVEL_CAPTION => page == RoomBox::GameOptions && view.trackbar_shows(TECH_LEVEL),
        SUPERWEAPON_LIMIT_CAPTION => {
            page == RoomBox::MoreOptions && view.trackbar_shows(SUPERWEAPON_LIMIT)
        }
        id => game_options_controls(page).contains(&id),
    }
}

#[derive(Debug, Clone)]
pub struct SetupView {
    pub campaign: bool,
    pub first_row: usize,
    pub row_count: usize,
    /// The first row of each page.
    pub pages: Vec<usize>,
    /// In VERA's roster, where the entries showing stand ([`roster_page`]).
    pub places: Vec<RosterPlace>,
    /// The rows (headers too) on the page showing.
    pub page_len: usize,
    /// The room shows country flags (the server has each member's locale):
    /// every roster row reserves the flag slot, so names line up.
    pub country_flags: bool,
    /// VERA's roster: how many places it scrolls through ([`RosterScroll`])
    /// and the last; [`Self::first_row`] is the place it shows.
    pub roster_scroll: (usize, usize),
    pub dialog: SetupDialog,
    pub locked: bool,
    /// C2's Short Game and Bases are held on in a tournament or clan room.
    pub short_game_locked: bool,
    /// The team header `0x794`; hidden in a clan room.
    pub team_header: bool,
    pub accept_enabled: bool,
    pub start_rules_ready: bool,
    /// VERA's room: every person in it is ready, so its host may start.
    pub players_ready: bool,
    /// VERA's room: the Start button's label, Cancel with the seconds left
    /// while its countdown runs.
    pub start_label: Option<String>,
    pub start_requested: bool,
    pub combos: Vec<SetupCombo>,
    pub trackbars: Vec<SetupTrackbar>,
    pub checks: [bool; 5],
    /// [`SESSION_CHECKBOXES`]' states.
    pub session_checks: [bool; 5],
    /// [`ROOM_CHECKBOXES`]' states.
    pub room_checks: [bool; 9],
    pub vera_pathfinding: bool,
    /// Indexed by the row on the page, up to [`SetupDialog::rows_per_page`].
    pub row_icons: [Option<SetupRowIcon>; MODERN_SETUP_ROWS],
    /// VERA's header rows, by the row on the page.
    pub headers: [Option<SetupHeader>; MODERN_SETUP_ROWS],
    /// Online, Lobby: the lobby offers visits to the public lobby.
    pub lobby_enabled: bool,
    /// The rows the host may drag to another box, in a room with teams.
    pub drag_rows: Vec<DragRow>,
    pub mode_label: String,
    pub map_label: String,
    pub selected_map_index: Option<usize>,
    pub cooperative: bool,
    pub cooperative_description: Option<String>,
}
impl SetupView {
    /// Whether VERA's team bar shows: in a room with teams, and for the
    /// host's Room size.
    pub fn team_bar(&self) -> bool {
        self.trackbars
            .iter()
            .any(|bar| matches!(bar.id, TEAM_COUNT | ROOM_SIZE) && bar.visible)
    }
    pub fn page(&self) -> &'static MenuPageSpec {
        self.dialog.page()
    }
    /// Whether trackbar `id` shows.
    pub fn trackbar_shows(&self, id: u16) -> bool {
        self.trackbars.iter().any(|bar| bar.id == id && bar.visible)
    }
    pub fn combo(&self, id: u16) -> Option<&SetupCombo> {
        self.combos.iter().find(|combo| combo.id == id)
    }
    /// The box a dragged `row` lands in when dropped on the box whose
    /// header is page row `header`: a team or the one box of a room with
    /// Teams Off, the spectators for a guest; not the box it is in.
    pub fn drop_group(&self, row: u8, header: usize) -> Option<SetupGroup> {
        let drag = self.drag_rows.iter().find(|drag| drag.row == row)?;
        let group = self.headers.get(header)?.as_ref()?.group;
        let fits = match group {
            SetupGroup::Team(_) | SetupGroup::Players => true,
            SetupGroup::Spectators => drag.may_watch,
            SetupGroup::NoTeam | SetupGroup::ClosedSeats => false,
        };
        (fits && group != drag.group && !self.locked).then_some(group)
    }
    /// The header whose Join button is `id`, while it shows one.
    pub fn header_button(&self, id: u16) -> Option<&SetupHeader> {
        self.headers
            .get(team_join_row(id)?)?
            .as_ref()
            .filter(|header| header.join.is_some())
    }
    pub fn enabled(&self, id: u16) -> bool {
        if matches!(
            id,
            CHAT | CHAT_LOG | GAME_OPTIONS_OK | MAP_OFFER_DOWNLOAD | MAP_OFFER_LEAVE
        ) || (id == EMOTE && self.dialog.wol())
            // A campaign room's Game Options holds only its speed.
            || (id == GAME_OPTIONS_PAGE && !self.campaign)
        {
            return true;
        }
        if self.locked {
            return false;
        }
        match id {
            BACK | CHAT | CHAT_LOG | GAME_OPTIONS => true,
            LOBBY => self.lobby_enabled,
            START => self.dialog.host && self.start_rules_ready && self.players_ready,
            CHOOSE_MAP => self.dialog.host && !self.campaign,
            PAGE => self.dialog.wol(),
            PREVIOUS_ROWS => self.first_row > 0,
            NEXT_ROWS => self.first_row + self.page_len < self.row_count,
            ACCEPT => !self.dialog.host && self.accept_enabled,
            0x54E | BASES if self.short_game_locked => false,
            id if CHECKBOXES.contains(&id)
                || id == VERA_PATHFINDING
                || SESSION_CHECKBOXES.contains(&id)
                || ROOM_CHECKBOXES.contains(&id) =>
            {
                self.dialog.host && !self.campaign
            }
            id if team_join_row(id).is_some() => self
                .header_button(id)
                .is_some_and(|header| header.join_enabled),
            id => {
                self.combo(id)
                    .is_some_and(|combo| combo.visible && combo.enabled)
                    || self
                        .trackbars
                        .iter()
                        .any(|bar| bar.id == id && bar.visible && bar.enabled)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupAction {
    Start,
    Accept,
    Back,
    ChooseMap,
    Select {
        control: u16,
        value: i32,
    },
    Toggle {
        control: u16,
    },
    Trackbar {
        control: u16,
        value: i32,
    },
    /// A header's Join, or the spectators' Watch, in VERA's room.
    Join {
        control: u16,
    },
    Chat(Vec<u16>),
    /// C2/C9 0x3ED sends the chat edit's text as an action message.
    Emote,
    Page,
    RosterPage {
        forward: bool,
    },
    /// VERA's Game Options box over the room opens on, or turns to, a page,
    /// or closes (`None`).
    GameOptions(Option<RoomBox>),
    /// Lobby in an online room: the public lobby, the room keeping this
    /// player's place.
    Lobby,
    /// The missing-map offer's answer: download the room's map, or leave.
    MapOffer {
        download: bool,
    },
    /// The host drops a dragged roster row on another box.
    DropRow {
        row: u8,
        group: SetupGroup,
    },
}

/// VERA asks a guest before downloading a room map it does not have, then
/// shows the download's progress until the map arrives.
#[derive(Debug, Clone)]
pub struct MapOffer {
    pub name: String,
    pub message: String,
    /// The primary button offers Download or Retry.
    pub button_key: &'static str,
    pub downloading: bool,
    /// When it opened: keys typed for the chat just before do not answer it.
    pub opened: Instant,
}

impl MapOffer {
    /// How long after opening the offer ignores Enter and Escape.
    pub const KEY_DELAY: crate::util::time::Duration =
        crate::util::time::Duration::from_millis(750);

    /// Whether a key now answers it.
    pub fn takes_keys(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.opened) >= Self::KEY_DELAY
    }
}

#[derive(Debug, Clone)]
pub struct MultiplayerSetupState {
    /// The first row of a native roster's page showing (Previous / Next).
    /// VERA's roster keeps the place it is scrolled to on its scrollbar
    /// node [`ROSTER_SCROLL`] instead.
    first_visible_row: usize,
    /// VERA's roster's place while the room hides behind the lobby (its
    /// dialog and scrollbar are torn down), for when it shows again.
    pub parked_roster_top: Option<usize>,
    pub chat: LanChatState,
    /// Whether the modern room's bottom transcript drawer is open.
    pub chat_log_expanded: bool,
    /// The start and progress at which the current chat-drawer transition began.
    chat_log_expansion_started: Option<Instant>,
    chat_log_expansion_from: f32,
    /// The chat's draft and view while the room hides behind the lobby
    /// (its dialog is torn down), for when it shows again.
    pub parked_chat: Option<crate::ui::lan_shell::ParkedChat>,
    pub notice: Option<crate::ui::shell::modal::ShellBox>,
    /// The row the open list belongs to. Joins, leaves, moves and paging
    /// put another row under its control, and a list whose row moved away
    /// closes, so a pick never changes whoever took its place.
    pub popup_row: Option<u8>,
    pub statics: SkirmishStatics,
    pub shown: bool,
    accept_flash_started: Option<Instant>,
    /// VERA's Game Options box is open over the room; it takes the room's
    /// input.
    pub game_options: bool,
    /// The page the Game Options box shows.
    pub game_options_page: RoomBox,
    /// VERA's missing-map offer; open until its map arrives, it takes the
    /// room's input.
    pub map_offer: Option<MapOffer>,
    /// The maps whose briefing VERA's room has looked for, by file name, so
    /// it points each one out once while the room stays open.
    briefings_checked: Vec<String>,
    /// VERA: when the host's Start began its countdown; the match starts
    /// when it runs out, and another Start press cancels it.
    start_countdown: Option<Instant>,
    /// The last second of the countdown the chat already counted down.
    countdown_announced: Option<u64>,
    /// The room's painted nodes, found when its page was built.
    pub room_nodes: std::cell::Cell<RoomNodes>,
}
impl Default for MultiplayerSetupState {
    fn default() -> Self {
        Self {
            first_visible_row: 0,
            parked_roster_top: None,
            chat: LanChatState::default(),
            chat_log_expanded: false,
            chat_log_expansion_started: None,
            chat_log_expansion_from: 0.0,
            parked_chat: None,
            notice: None,
            popup_row: None,
            statics: SkirmishStatics::default(),
            shown: false,
            accept_flash_started: None,
            game_options: false,
            game_options_page: RoomBox::GameOptions,
            map_offer: None,
            briefings_checked: Vec::new(),
            start_countdown: None,
            countdown_announced: None,
            room_nodes: std::cell::Cell::default(),
        }
    }
}
impl MultiplayerSetupState {
    /// Begin (or reverse) the room chat drawer's open animation.
    pub fn set_chat_log_expanded(&mut self, expanded: bool, now: Instant) {
        if self.chat_log_expanded == expanded {
            return;
        }
        self.chat_log_expansion_from = self.chat_log_expansion_progress(now);
        self.chat_log_expanded = expanded;
        self.chat_log_expansion_started = Some(now);
    }

    /// The eased open fraction, including smooth reversals while the pointer moves.
    pub fn chat_log_expansion_progress(&self, now: Instant) -> f32 {
        let target = if self.chat_log_expanded { 1.0 } else { 0.0 };
        let Some(started) = self.chat_log_expansion_started else {
            return target;
        };
        let elapsed = now.saturating_duration_since(started).as_millis() as f32;
        let t = (elapsed / CHAT_LOG_EXPANSION_MS as f32).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.chat_log_expansion_from + (target - self.chat_log_expansion_from) * eased
    }

    /// Next repaint while the panel is opening or closing.
    pub fn poll_chat_log_expansion(&mut self, now: Instant) -> Option<Instant> {
        let started = self.chat_log_expansion_started?;
        if now.saturating_duration_since(started).as_millis() >= u128::from(CHAT_LOG_EXPANSION_MS) {
            self.chat_log_expansion_started = None;
            None
        } else {
            Some(now + crate::util::time::Duration::from_millis(16))
        }
    }

    /// VERA: begins the host's start countdown, or cancels a running one;
    /// whether it is running now.
    pub fn toggle_start_countdown(&mut self, now: Instant) -> bool {
        self.start_countdown = match self.start_countdown {
            Some(_) => None,
            None => Some(now),
        };
        self.countdown_announced = None;
        self.start_countdown.is_some()
    }

    /// Whether the start countdown is running.
    pub fn start_counting(&self) -> bool {
        self.start_countdown.is_some()
    }

    /// The seconds left, once for each second of the countdown (5, 4 ... 1),
    /// for the room to count them down in its chat.
    pub fn countdown_tick(&mut self, now: Instant) -> Option<u64> {
        let left = self.start_countdown_left(now)?;
        if left == 0 || self.countdown_announced == Some(left) {
            return None;
        }
        self.countdown_announced = Some(left);
        Some(left)
    }

    /// The whole seconds left of the start countdown while it runs.
    pub fn start_countdown_left(&self, now: Instant) -> Option<u64> {
        let started = self.start_countdown?;
        let elapsed = now.saturating_duration_since(started).as_millis() as u64;
        Some(START_COUNTDOWN_SECS.saturating_sub(elapsed / 1000))
    }

    /// Ends a countdown that has run out, and says so: the caller starts
    /// the match. Otherwise the next time its seconds change.
    pub fn poll_start_countdown(&mut self, now: Instant) -> (bool, Option<Instant>) {
        let Some(started) = self.start_countdown else {
            return (false, None);
        };
        let elapsed = now.saturating_duration_since(started);
        let total = crate::util::time::Duration::from_secs(START_COUNTDOWN_SECS);
        if elapsed >= total {
            self.start_countdown = None;
            return (true, None);
        }
        let next_second = crate::util::time::Duration::from_millis(1000 - (elapsed.as_millis() % 1000) as u64);
        (false, Some(now + next_second))
    }

    /// The page showing, of the pages starting at rows `pages`.
    fn page(&self, pages: &[usize]) -> usize {
        pages
            .iter()
            .rposition(|start| *start <= self.first_visible_row)
            .unwrap_or(0)
    }
    /// The first row of the page showing, of the pages starting at `pages`.
    pub fn first_row(&self, pages: &[usize]) -> usize {
        pages.get(self.page(pages)).copied().unwrap_or(0)
    }
    /// Shows the page of `row`, of pages `rows` long.
    pub fn show_row(&mut self, row: usize, rows: usize) {
        self.first_visible_row = row / rows * rows;
    }
    pub fn page_rows(&mut self, pages: &[usize], forward: bool) {
        let page = self.page(pages);
        let page = if forward {
            (page + 1).min(pages.len().saturating_sub(1))
        } else {
            page.saturating_sub(1)
        };
        self.first_visible_row = pages.get(page).copied().unwrap_or(0);
    }
    /// An open roster list owns the wheel even at its ends. Once it closes,
    /// the same gesture over the roster (its area node `area`) scrolls the
    /// teams again: its scrollbar node `scroll` ([`ROSTER_SCROLL`], one
    /// place a step) moves and reports `Scrolled`, on which the host closes
    /// the open list.
    pub fn wheel(
        &self,
        gui: &mut Gui,
        area: Option<NodeId>,
        scroll: Option<NodeId>,
        chat_log: Option<NodeId>,
        view: &SetupView,
        layout: &MultiplayerSetupLayout,
        x: i32,
        y: i32,
        lines: f32,
        now: u64,
    ) -> bool {
        if self.game_options || self.map_offer.is_some() || lines == 0.0 {
            return false;
        }
        // Three places a notch of fractional lines, at least one, at most 30.
        let step = ((lines * 3.0).round() as i32).clamp(-30, 30);
        let step = if step == 0 {
            lines.signum() as i32
        } else {
            step
        };
        if gui.wheel_popup(-step, x, y, now) {
            return true;
        }
        // The expanded chat overlays the roster, so it must take wheel input
        // before the roster area can claim the same point.
        if layout.chat_log.contains(x, y) {
            if let Some(log) = chat_log {
                gui.wheel_list(log, step, now);
            }
            return true;
        }
        if layout.roster_scroll(view).is_none() {
            return false;
        }
        // Over the roster, its cells or the gaps between them.
        if area.is_some_and(|area| gui.hit_at(area, x, y, false).is_some()) {
            if let Some(scroll) = scroll {
                gui.wheel_list(scroll, step, now);
            }
            return true;
        }
        false
    }
    /// Whether the room looks for `file`'s briefing now: only the first time
    /// it shows that map.
    pub fn first_briefing_check(&mut self, file: &str) -> bool {
        if self
            .briefings_checked
            .iter()
            .any(|checked| checked.eq_ignore_ascii_case(file))
        {
            return false;
        }
        self.briefings_checked.push(file.to_owned());
        true
    }
    /// Opens the Game Options box on `page`, turns it to `page`, or closes
    /// it (`None`).
    pub fn show_game_options(&mut self, page: Option<RoomBox>) {
        self.game_options = page.is_some();
        self.game_options_page = page.unwrap_or_default();
    }
    pub fn accept_highlight(&mut self, enabled: bool, now: Instant) -> bool {
        if !enabled {
            self.accept_flash_started = None;
            return false;
        }
        // 612B70's 4DC timer highlight, from the first frame it is armed.
        let started = *self.accept_flash_started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started).as_millis() as u64;
        vera20k_gui::time::blink_phase(0, elapsed)
    }
}

/// VERA's Game Options popup over the room ([`SetupDialog::modern`]): Red
/// Alert 2's 451x326 box, as the online lobby's popups use, with the room's
/// own option controls in its right half, clear of the art's Desolator.
#[derive(Debug, Clone, Copy)]
pub struct GameOptionsLayout {
    pub dialog: RectPx,
    pub pathfinding: RectPx,
    pub ok: RectPx,
    /// [`GAME_OPTIONS_PAGE`], left of OK.
    pub page: RectPx,
}

/// The roster's column captions (ids `0xFF00..`) and the option trackbars'
/// captions.
const LABELS: [&str; 5] = [
    "GUI:Players",
    "GUI:Side",
    "GUI:Color",
    "GUI:StartPosition",
    "GUI:Team",
];
const OPTION_LABELS: [(u16, &str); 3] = [
    (OPTION_CAPTIONS[0], "GUI:GameSpeed"),
    (OPTION_CAPTIONS[1], "GUI:Credits"),
    (OPTION_CAPTIONS[2], "GUI:UnitCount"),
];

#[derive(Debug, Clone)]
pub struct MultiplayerSetupLayout {
    pub page: MenuPageLayout,
    /// Whether VERA's send key sits beside the room's chat edit, narrowing
    /// that edit. Off keeps the native room layout.
    touch_send: bool,
    /// VERA's roster ([`SetupDialog::modern`]): plain rows in one column,
    /// placed by [`Self::arrange_roster`].
    pub roster: bool,
    /// Rows past [`SetupDialog::rows_per_page`] are never shown. On a
    /// header row of VERA's roster, the first is its caption.
    pub combos: [[RectPx; 5]; MODERN_SETUP_ROWS],
    /// A header row's Join button and the host's Add AI list.
    pub header_controls: [(RectPx, RectPx); MODERN_SETUP_ROWS],
    /// In VERA's roster, each row's whole width in its column.
    pub roster_rows: [RectPx; MODERN_SETUP_ROWS],
    /// In VERA's roster, the box around each header's group, by the
    /// header's row: a press in it joins the group.
    pub group_boxes: [Option<RectPx>; MODERN_SETUP_ROWS],
    pub roster_navigation: [RectPx; 2],
    pub roster_page_label: RectPx,
    /// In VERA's roster, the area it scrolls in, its scrollbar at the right.
    pub roster_area: RectPx,
    /// In VERA's roster, where its entries' parts stand across it.
    roster_columns: RosterColumns,
    /// In VERA's room, the chat's column at 800x600: its left edge and
    /// width.
    /// Where VERA's roster's entries end, in 800x600 pixels: over the team
    /// bar in a room with one.
    pub roster_bottom: i32,
    roster_limit: i32,
    roster_clip_bottom: i32,
    pub flags: [RectPx; MODERN_SETUP_ROWS],
    /// In VERA's roster, the box inside each row's Side cell face where the
    /// side picture ([`SetupRowIcon::country`]) stands, left of the side name.
    pub side_picture: [RectPx; MODERN_SETUP_ROWS],
    /// In VERA's roster, each row's status slot (hourglass), rank badge and
    /// country flag in its margin, and its ping at the Player cell's right.
    pub row_status: [RectPx; MODERN_SETUP_ROWS],
    pub row_rank: [RectPx; MODERN_SETUP_ROWS],
    pub row_flag: [RectPx; MODERN_SETUP_ROWS],
    pub row_ping: [RectPx; MODERN_SETUP_ROWS],
    pub acceptance: [RectPx; MODERN_SETUP_ROWS],
    /// C2/C9 emote button; `None` on BC/BD.
    pub emote: Option<RectPx>,
    /// The LAN room's send key, in the online room's emote slot; `None` online.
    send_key: Option<RectPx>,
    pub chat: RectPx,
    pub chat_log: RectPx,
    /// In the room, or in [`Self::game_options`] when it is `Some`, with
    /// the trackbars of [`OPTION_TRACKBARS`] and [`Self::option_labels`].
    pub checkboxes: [RectPx; 5],
    /// [`SESSION_CHECKBOXES`], on Game Options' first page.
    pub session_checkboxes: [RectPx; 5],
    /// [`ROOM_CHECKBOXES`], on Game Options' second page.
    pub room_checkboxes: [RectPx; 9],
    /// [`TECH_LEVEL`]'s label, on Game Options' first page.
    pub tech_level_label: RectPx,
    /// [`SUPERWEAPON_LIMIT`]'s label, on Game Options' second page.
    pub superweapon_limit_label: RectPx,
    /// VERA's team bar under the roster, with the Teams count's label, the
    /// host's Room size's, and the host's Quick Team Setup, in a room with
    /// teams, and Bulk Seat Actions.
    pub team_bar: Option<RectPx>,
    pub teams_label: RectPx,
    pub room_size_label: RectPx,
    pub team_menu: Option<RectPx>,
    pub seat_menu: Option<RectPx>,
    /// The team bar's Auto-ready checkbox, the host's, over its lists.
    pub auto_ready: Option<RectPx>,
    pub trackbars: [(u16, RectPx); 8],
    pub labels: Vec<(&'static str, RectPx)>,
    pub option_labels: [(&'static str, RectPx); 3],
    pub game_options: Option<GameOptionsLayout>,
    /// VERA's missing-map offer, a screen-centred two-button box.
    pub map_offer: crate::ui::shell::modal::BoxParts,
    /// The OK of the notice 0xCE ([`MultiplayerSetupState::notice`]).
    pub notice_ok: RectPx,
    pub map_preview: RectPx,
    pub cooperative_description: RectPx,
    pub mode_label: RectPx,
    pub map_label: RectPx,
}
impl MultiplayerSetupLayout {
    pub fn new(dialog: SetupDialog, width: i32, height: i32, responsive: bool) -> Self {
        Self::new_with_chat_log(dialog, width, height, responsive, false)
    }

    pub fn new_with_chat_log(
        dialog: SetupDialog,
        width: i32,
        height: i32,
        responsive: bool,
        chat_log_expanded: bool,
    ) -> Self {
        let host = dialog.host;
        let spec = dialog.page();
        let mut page = if responsive {
            // VERA's room fills the window: its shell stands at the right
            // edge, and its roster and chat spread over the rest.
            let scale = crate::ui::shell::geom::shell_scale(width, height);
            menu_page::compute_layout_on(
                spec,
                if dialog.modern {
                    scale.anchored_right()
                } else {
                    scale
                },
            )
        } else {
            menu_page::compute_layout(spec, width as u32, height as u32)
        };
        let scale = page.scale;
        let place = Placer::on(scale, width, height);
        let rect = |x, y, w, h| place.px(x, y, w, h);
        // `shell_layout.ini`'s BC/BD/C2/C9: the original relayout
        // 0x60C4A0 -> 0x60C0C0 keeps the body at its resource places and
        // anchors the heading, status line, preview and map texts.
        let section = match (dialog.flavor, host) {
            (SetupFlavor::Lan, true) => "0xBC",
            (SetupFlavor::Lan, false) => "0xBD",
            (SetupFlavor::Wol, true) => "0xC2",
            (SetupFlavor::Wol, false) => "0xC9",
        };
        let rects = layout_data::place(section, scale, width, height);
        let at = |id| rects.get(id).unwrap_or_default();
        page.title = at(0x694);
        if host {
            page.title.y -= scale.scale_rect(RectPx::new(0, 0, 0, 2)).h;
        }
        page.status_help = at(0x695);
        let combos = std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                let (x, w) = [(49, 100), (201, 78), (294, 27), (334, 25), (374, 25)][column];
                let window = child_window(x, 22 + row as i32 * 16, w, 74);
                scale.scale_rect(RectPx::new(window.x, window.y, window.w, 24))
            })
        });
        // C2's sixth row icons sit 2 px higher (template 101); VERA keeps
        // C9's at 166.
        let icon_y = |row: usize| 36 + row as i32 * 26;
        let mut layout = Self {
            page,
            touch_send: true,
            roster: false,
            combos,
            header_controls: [Default::default(); MODERN_SETUP_ROWS],
            roster_rows: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            group_boxes: [None; MODERN_SETUP_ROWS],
            roster_navigation: [at(PREVIOUS_ROWS), at(NEXT_ROWS)],
            roster_page_label: at(0xFF05),
            roster_area: RectPx::new(0, 0, 0, 0),
            roster_columns: RosterColumns::new(RectPx::new(0, 0, ROSTER_W + ROSTER_SPARE_W, 0)),
            roster_bottom: ROSTER_BOTTOM,
            roster_limit: ROSTER_BOTTOM,
            roster_clip_bottom: ROSTER_BOTTOM,
            flags: std::array::from_fn(|row| rect(240, 36 + row as i32 * 26, 49, 21)),
            side_picture: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            row_status: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            row_rank: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            row_flag: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            row_ping: [RectPx::new(0, 0, 0, 0); MODERN_SETUP_ROWS],
            acceptance: std::array::from_fn(|row| {
                if dialog.wol() {
                    rect(50, icon_y(row), 16, 21)
                } else {
                    rect(42, icon_y(row), 28, 21)
                }
            }),
            emote: rects.get(EMOTE),
            send_key: None,
            chat: at(CHAT),
            chat_log: at(CHAT_LOG),
            checkboxes: CHECKBOXES.map(at),
            session_checkboxes: [RectPx::new(0, 0, 0, 0); 5],
            room_checkboxes: [RectPx::new(0, 0, 0, 0); 9],
            tech_level_label: RectPx::new(0, 0, 0, 0),
            superweapon_limit_label: RectPx::new(0, 0, 0, 0),
            team_bar: None,
            teams_label: RectPx::new(0, 0, 0, 0),
            room_size_label: RectPx::new(0, 0, 0, 0),
            team_menu: None,
            seat_menu: None,
            auto_ready: None,
            trackbars: [
                (SPEED, at(SPEED)),
                (CREDITS, at(CREDITS)),
                (UNITS, at(UNITS)),
                (DIFFICULTY, at(DIFFICULTY)),
                (TEAM_COUNT, RectPx::new(0, 0, 0, 0)),
                (SUPERWEAPON_LIMIT, RectPx::new(0, 0, 0, 0)),
                (TECH_LEVEL, RectPx::new(0, 0, 0, 0)),
                (ROOM_SIZE, RectPx::new(0, 0, 0, 0)),
            ],
            labels: LABELS
                .iter()
                .zip(0xFF00..)
                .map(|(key, id)| (*key, at(id)))
                .collect(),
            option_labels: OPTION_LABELS.map(|(id, key)| (key, at(id))),
            game_options: None,
            map_offer: crate::ui::shell::modal::menu_message_box(2, width, height),
            notice_ok: crate::ui::shell::modal::menu_message_box(1, width, height).button(0),
            cooperative_description: at(0xFF06),
            map_preview: at(MAP_PREVIEW),
            mode_label: at(0x6EC),
            map_label: at(0x5A8),
        };
        if dialog.modern {
            // Retail's guest dialogs seat the chat edit two pixels lower than
            // the host's; VERA's room keeps one chat row for every seat.
            if !host
                && let Some(host_chat) = layout_data::place("0xC2", scale, width, height).get(CHAT)
            {
                layout.chat.y = host_chat.y;
                layout.chat.h = host_chat.h;
            }
            // The LAN room's chat row is the online room's: its send key takes
            // the emote button's authored slot, so both rooms lay out alike.
            let send_template = (!dialog.wol())
                .then(|| {
                    layout_data::place(if host { "0xC2" } else { "0xC9" }, scale, width, height)
                        .get(EMOTE)
                })
                .flatten();
            layout.move_options_into_popup(send_template, host, chat_log_expanded);
        }
        layout
    }

    /// VERA: the one ground of the room's columns over a wide page's picture:
    /// from over the roster's labels to under the chat's edit line and the
    /// team bar.
    pub fn wide_ground(&self) -> RectPx {
        let pad = (4.0 * self.page.scale.factor()).round() as i32;
        let (area, log, edit) = (self.roster_area, self.chat_log, self.chat);
        let labels = self.labels.iter().map(|(_, rect)| rect.y);
        let y = labels.chain([area.y]).min().unwrap_or(area.y);
        let bar = self.team_bar.map_or(0, |bar| bar.y + bar.h);
        let bottom = (area.y + area.h).max(edit.y + edit.h).max(bar);
        RectPx::new(area.x, y, log.x + log.w - area.x, bottom - y).outset(pad)
    }

    /// The layout with VERA's send key beside the room's chat edit.
    pub fn with_touch_send(mut self, on: bool) -> Self {
        self.touch_send = on;
        self
    }

    /// The online room already has an emote button beside its chat edit.
    fn shows_chat_send(&self, dialog: SetupDialog) -> bool {
        self.touch_send && !dialog.wol()
    }

    /// The chat edit leaves room for the LAN send button when it is shown.
    pub fn chat_text(&self, dialog: SetupDialog) -> RectPx {
        // The room's chat row is the same online and on the LAN: `chat` is
        // already narrowed for the key beside it.
        if self.roster {
            self.chat
        } else if self.shows_chat_send(dialog) {
            // Share the chat log's right edge with the send key. These are
            // authored-size dimensions so the same gap and key scale with
            // the room at every window size.
            let scale = self.page.scale;
            let key_and_gap = scale.scale_rect(RectPx::new(0, 0, 23 + 4, 0)).w;
            let edit_frame_inset = scale.scale_rect(RectPx::new(0, 0, 8, 0)).w;
            RectPx::new(
                self.chat_log.x + scale.scale_rect(RectPx::new(0, 0, 2, 0)).w,
                self.chat.y,
                (self.chat_log.w - key_and_gap + edit_frame_inset).max(1),
                self.chat.h,
            )
        } else {
            self.chat
        }
    }

    /// VERA's send key beside the chat edit, when this platform shows it.
    pub fn chat_send(&self, dialog: SetupDialog) -> Option<RectPx> {
        if self.roster {
            return self
                .shows_chat_send(dialog)
                .then_some(self.send_key)
                .flatten();
        }
        self.shows_chat_send(dialog).then(|| {
            let scale = self.page.scale;
            let key = scale.scale_rect(RectPx::new(0, 0, 23, 20));
            // Sit on the input's own row, as the online room's emote button
            // does, rather than rising into the transcript's scroll lane.
            RectPx::new(
                self.chat_log.x + self.chat_log.w - key.w,
                self.chat.y,
                key.w,
                key.h,
            )
        })
    }

    /// Whether the pointer is over the editor or visible transcript. Hovering
    /// either part expands the reference-sized resting panel to the roster top.
    pub fn chat_hover_area_contains(&self, x: i32, y: i32) -> bool {
        if self.chat_log.h <= 0 {
            return self.chat.contains(x, y);
        }
        let left = self.chat.x.min(self.chat_log.x);
        let right = (self.chat.x + self.chat.w).max(self.chat_log.x + self.chat_log.w);
        // The drawer's own top: the roster's cells above a resting drawer must
        // not open it, and a pointer inside a growing drawer stays inside.
        let top = self.chat.y.min(self.chat_log.y);
        let bottom = (self.chat.y + self.chat.h).max(self.chat_log.y + self.chat_log.h);
        x >= left && x < right && y >= top && y < bottom
    }

    /// VERA's room: a full-width roster, with team controls and an expandable
    /// chat panel sharing the bottom row. Options stay in Game Options,
    /// centred over the room.
    fn move_options_into_popup(
        &mut self,
        send_template: Option<RectPx>,
        host: bool,
        chat_log_expanded: bool,
    ) {
        let scale = self.page.scale;
        let lan = send_template.is_some();
        if lan {
            self.emote = send_template;
        }
        let base = |x, y, w, h| scale.scale_rect(RectPx::new(x, y, w, h));
        // The window in the shell's 800x600 pixels: on a wider one, the
        // shell stands at its right edge and the spare width is at the left.
        let window = scale.base_rect(scale.window());
        let left = window.x + ROOM_FRAME_W + ROOM_EDGE_GAP;
        let right = window.x + window.w - ROOM_RIGHT_PANEL_W - ROOM_MARGIN;
        let width = right - left;
        // Give the roster all horizontal room before reserving its scrollbar
        // lane. The transcript moves below it instead of pinching each team
        // frame into a narrow column beside chat.
        let usable_width = width - ROSTER_SCROLL_LANE_W;
        let roster_w = usable_width;
        let team_bar_w = Self::team_bar_width(true, host, host);
        let chat_x = left + team_bar_w + CHAT_PANEL_GAP;
        // Extend the chat through the roster scrollbar lane so the log,
        // chat scrollbar and send key share the roster's right edge.
        let chat_width = usable_width + ROSTER_SCROLL_LANE_W - team_bar_w - CHAT_PANEL_GAP - 3;
        // Where the shell's menu boxes sit on the 800x600 page, centred
        // left of its right panel: as far again left as the window reaches.
        let options = crate::ui::shell::modal::menu_box(SHELL_BASE_W, SHELL_BASE_H)
            .translate(window.x / 2, 0);
        let popup = |x, y, w, h| base(options.x + x, options.y + y, w, h);
        let form_row = |index| crate::ui::shell::modal::game_options_form_row(options, index);
        // The same two columns as the checkboxes below: each trackbar's
        // label in the left one, the trackbar (its art's own width) starting
        // the right one.
        for (index, (_, label)) in self.option_labels.iter_mut().enumerate() {
            *label = scale.scale_rect(form_row(index).0);
        }
        // The first page: Tech Level under Unit Count; the second: the
        // Superweapon Limit at the top.
        let tech_level = form_row(OPTION_TRACKBARS.len());
        for (id, bar) in &mut self.trackbars {
            if let Some(index) = OPTION_TRACKBARS.iter().position(|option| option == id) {
                *bar = scale.scale_rect(form_row(index).1);
            }
            match *id {
                TECH_LEVEL => *bar = scale.scale_rect(tech_level.1),
                SUPERWEAPON_LIMIT => *bar = scale.scale_rect(form_row(0).1),
                _ => {}
            }
        }
        self.tech_level_label = scale.scale_rect(tech_level.0);
        self.superweapon_limit_label = scale.scale_rect(form_row(0).0);
        // Two columns of checkboxes on each page, the left one over the art.
        // The first page has the native five, then beside them the four
        // C2 keeps hidden, Bases next to Short Game, which it ties to it, and
        // VERA's No Harvester Auto-Attack under Harvester Truce.
        let column = |left: bool, top: i32, index: i32| {
            let y = top + 22 * index;
            if left {
                popup(24, y, 185, 17)
            } else {
                popup(215, y, 226, 17)
            }
        };
        for (index, checkbox) in self.checkboxes.iter_mut().enumerate() {
            *checkbox = column(true, 154, index as i32);
        }
        for (index, checkbox) in self.session_checkboxes.iter_mut().enumerate() {
            *checkbox = column(false, 154, index as i32);
        }
        // The second page: Destroyable Bridges, In-game Allying, Terrain
        // Deformation and Building Production Queue, then the four bans and,
        // in the wider column its label needs, Fix Original Gameplay Bugs.
        let more = |left, index| column(left, 70, index);
        self.room_checkboxes = [
            more(true, 0),
            more(true, 1),
            more(false, 0),
            more(false, 1),
            more(false, 2),
            more(false, 3),
            more(true, 2),
            more(true, 3),
            more(false, 4),
        ];
        self.game_options = Some(GameOptionsLayout {
            dialog: popup(0, 0, options.w, options.h),
            pathfinding: column(true, 154, 5),
            ok: popup(276, 292, 124, 24),
            page: popup(51, 292, 124, 24),
        });
        // The roster's column: the labels over its cells, the area it
        // scrolls in and, at its foot, the team bar.
        self.roster = true;
        let my = ROSTER_BOX_MARGIN.1;
        let columns = RosterColumns::new(RectPx::new(left, 0, roster_w, 0));
        let area = RectPx::new(
            left,
            ROSTER_TOP - my,
            roster_w + ROSTER_SCROLL_LANE_W,
            ROSTER_BOTTOM - ROSTER_TOP + 2 * my,
        );
        self.roster_area = scale.scale_rect(area);
        self.roster_columns = columns;
        self.labels = columns.labels(scale).collect();
        let chat = scale.base_rect(self.chat);
        // Preserve the measured bottom edge as the authored 800x600 layout
        // scales. The extra pixel comes from rounding the 3px frame spacing.
        let scaled_frame_spacing = scale.scale_rect(RectPx::new(0, 0, 0, 3)).h;
        let log_bottom = CHAT_LOG_BOTTOM.min(chat.y - CHAT_INPUT_GAP) + scaled_frame_spacing - 3;
        let log_top = if chat_log_expanded {
            (log_bottom - CHAT_LOG_OPEN_H).max(ROSTER_TOP - my + 1)
        } else {
            log_bottom - CHAT_LOG_REST_H
        };
        // Keep the team controls fixed against the input row. Hovering only
        // opens the transcript above the editor; it must not move the roster
        // or the controls beside it.
        self.roster_limit = chat.y + chat.h - my;
        // Keep the resting chat panel below the roster. Open, the log grows
        // upward over the roster area without moving the teams or chat editor.
        self.roster_clip_bottom = log_bottom - CHAT_LOG_REST_H - CHAT_DRAWER_GAP - my;
        self.chat_log = base(chat_x, log_top, chat_width, log_bottom - log_top);
        self.arrange_team_bar(true, host, host);
        // Use the scrollbar child geometry itself as the right-column anchor.
        // The two pixels at its right are the list frame; the light line is
        // the track's shared visible edge.
        let roster_scroll =
            ShellListGeometry::scrollbar_rect(self.roster_area, ListMetrics::scaled(scale), 1);
        let shared_right = roster_scroll.x + roster_scroll.w - 2;
        self.chat_log.w += shared_right - (self.chat_log.x + self.chat_log.w);
        // The chat editor spans the room's lower edge. The log is revealed
        // by hovering the chat area, so no separate toggle takes editor width.
        self.chat = base(chat_x, chat.y - 3, chat_width - 34, chat.h);
        if let Some(emote) = &mut self.emote {
            *emote = scale.derive_rect(*emote, |emote| {
                RectPx::new(right - 26, emote.y, emote.w, emote.h)
            });
            // The authored y offset is already scaled by derive_rect. Apply
            // the measured three-pixel visual lift afterward so rounding at
            // 1280x720 doesn't turn it into four pixels.
            emote.y -= 3;
        }
        // The atlas sprite sits a couple of authored pixels inside its
        // control rectangle. Preserve the established 800/1280 placement;
        // compensate only for the extra scale rounding at larger sizes.
        let button_rounding = scale.scale_rect(RectPx::new(0, 0, 2, 0)).w - 2;
        if let Some(emote) = &mut self.emote {
            emote.x += button_rounding;
            self.chat.w += button_rounding;
        }
        // Keep the edit frame aligned with the transcript. Its retail
        // frame paints one pixel to the left of the control rect, so
        // compensate there and reclaim four authored pixels from the
        // native emote slot for the reference's narrow input-to-key gap.
        let input_inset = scale.scale_rect(RectPx::new(0, 0, 1, 0)).w;
        let input_extension = scale.scale_rect(RectPx::new(0, 0, 4, 0)).w;
        // At the 1.8x layout and above, scaling those four authored pixels
        // widens the physical gap beyond the four-pixel reference. Keep
        // the 800/1280 captures intact and compensate for the excess
        // relative to the established 1.2x baseline.
        let input_gap_rounding = ((scale.factor() - 1.2).max(0.0) * 4.0).round() as i32;
        self.chat.x += input_inset;
        self.chat.w += input_extension + input_gap_rounding;
        if lan {
            self.send_key = self.emote.take();
        }
        // The status line along the bottom from the window's left edge.
        self.page.status_help = scale.derive_rect(self.page.status_help, |line| {
            RectPx::new(window.x + line.x, line.y, line.w - window.x, line.h)
        });
    }
    /// The frame follows the roster's width. Only visible rows reserve
    /// height at its foot; widening the window keeps the controls in place.
    fn arrange_team_bar(&mut self, teams: bool, host: bool, room_size: bool) {
        let scale = self.page.scale;
        let (mx, my) = ROSTER_BOX_MARGIN;
        let slider_rows = i32::from(teams) + i32::from(room_size);
        let menus = host && slider_rows > 0;
        // The host's Auto-ready row sits between the sliders and the lists.
        let check_rows = i32::from(menus);
        let rows = slider_rows + check_rows + i32::from(menus);
        let bar_h = (slider_rows + check_rows) * TEAM_BAR_ROW_H + i32::from(menus) * TEAM_BAR_MENU_ROW_H;
        let controls_top = self.roster_limit + my - bar_h;
        // The host's full box rises to the top of the resting chat log beside
        // it, its controls centred inside; a shorter box keeps its own height.
        let box_top = if menus {
            controls_top.min(self.roster_clip_bottom + CHAT_DRAWER_GAP + my)
        } else {
            controls_top
        };
        let bar = RectPx::new(
            self.roster_columns.x - mx,
            box_top + (controls_top - box_top) / 2,
            Self::team_bar_width(teams, host, room_size),
            bar_h,
        );
        let frame = RectPx::new(bar.x, box_top, bar.w, controls_top + bar_h - box_top);
        // Its painted bottom line sits one pixel below the chat editor's frame at every
        // size (measured at 1.0 and 1.3), so the box ends a pixel short of it.
        self.team_bar = (rows > 0).then(|| {
            let mut rect = scale.scale_rect(frame);
            rect.h -= 1;
            rect
        });
        self.roster_bottom = (if rows == 0 {
            self.roster_limit
        } else {
            box_top - ROSTER_GROUP_GAP - my
        })
        .min(self.roster_clip_bottom);
        self.roster_area = scale.scale_rect(RectPx::new(
            self.roster_columns.x - ROSTER_INSET,
            ROSTER_TOP - my,
            self.roster_columns.w + ROSTER_SPARE_W + ROSTER_SCROLL_LANE_W,
            self.roster_bottom - ROSTER_TOP + 2 * my,
        ));

        let at = |part: RectPx, row| {
            scale.scale_rect(part.translate(bar.x + TEAM_BAR_INSET, bar.y + row * TEAM_BAR_ROW_H))
        };
        let small = self.control_scale(TEAM_COUNT);
        let zero = RectPx::new(0, 0, 0, 0);
        for (id, window) in &mut self.trackbars {
            let (visible, row, label) = match *id {
                TEAM_COUNT => (teams, 0, &mut self.teams_label),
                ROOM_SIZE => (room_size, i32::from(teams), &mut self.room_size_label),
                _ => continue,
            };
            if visible {
                *label = at(TEAM_BAR_LABEL, row);
                let corner = small.base_rect(at(TEAM_BAR_TRACKBAR, row));
                let (w, h) = TEAM_BAR_TRACKBAR_WINDOW;
                *window = small.scale_rect(RectPx::new(corner.x, corner.y, w, h));
            } else {
                (*label, *window) = (zero, zero);
            }
        }
        let menu = |column| {
            let part = TEAM_BAR_MENU.translate(column * (TEAM_BAR_MENU.w + TEAM_BAR_GAP), 0);
            at(part, slider_rows + check_rows)
        };
        self.auto_ready = menus.then(|| at(TEAM_BAR_CHECKBOX, slider_rows));
        self.team_menu = (menus && teams).then(|| menu(0));
        self.seat_menu = menus.then(|| menu(i32::from(teams)));
    }

    fn team_bar_width(teams: bool, host: bool, room_size: bool) -> i32 {
        let track_right = if teams || room_size {
            TEAM_BAR_TRACKBAR.x + TEAM_BAR_TRACKBAR.w
        } else {
            0
        };
        let slider_rows = i32::from(teams) + i32::from(room_size);
        let menu_columns = if host && slider_rows > 0 {
            i32::from(teams) + 1
        } else {
            0
        };
        let menu_right = if menu_columns > 0 {
            menu_columns * TEAM_BAR_MENU.w + (menu_columns - 1) * TEAM_BAR_GAP
        } else {
            0
        };
        2 * TEAM_BAR_INSET + track_right.max(menu_right)
    }

    /// Where VERA's roster's entries fit ([`roster_page`]).
    pub fn roster_frame(&self) -> RosterFrame {
        RosterFrame {
            bottom: self.roster_bottom,
            pairs: self.roster && self.roster_columns.pairs(),
        }
    }
    /// VERA's team bar for the room: with or without teams, and with or
    /// without the host's Room size ([`Self::arrange_team_bar`]).
    pub fn fit_team_bar(&mut self, dialog: SetupDialog, teams: bool, room_size: bool) {
        if self.roster {
            self.arrange_team_bar(teams, dialog.host, room_size);
        }
    }
    /// VERA's roster: each entry showing where [`roster_page`] puts it, a
    /// header's caption, Add AI and Join along its band, and a row's cells
    /// along its line. Groups standing two abreast have the column labels
    /// over each half.
    pub fn arrange_roster(
        &mut self,
        places: &[RosterPlace],
        headers: &[Option<SetupHeader>; MODERN_SETUP_ROWS],
    ) {
        let scale = self.page.scale;
        let rect = |x, y, w, h| scale.scale_rect(RectPx::new(x, y, w, h));
        if places.iter().any(|place| place.span != RosterSpan::Full) {
            let halves = [RosterSpan::Left, RosterSpan::Right];
            self.labels = halves
                .into_iter()
                .flat_map(|span| self.roster_columns.span(span).labels(scale))
                .collect();
        }
        for (position, place) in places.iter().enumerate().take(MODERN_SETUP_ROWS) {
            let columns = self.roster_columns.span(place.span);
            let (x, y) = (columns.x, place.y);
            if place.header {
                self.combos[position][0] = rect(x, y, columns.caption_w, ROSTER_HEADER_H);
                let (dx, w) = columns.add_ai;
                // The Join (or Watch) button: as wide as its word, kept just
                // inside the group box's right edge, centred on the header.
                let label = headers
                    .get(position)
                    .and_then(|header| header.as_ref())
                    .and_then(|header| header.join.as_deref());
                let join_w = columns.join_w(label);
                let join_x = x + columns.w + ROSTER_BOX_MARGIN.0 + ROSTER_BOX_RIGHT_EXTRA
                    - ROSTER_JOIN_INSET
                    - join_w;
                let join_y = y + (ROSTER_HEADER_H - ROSTER_JOIN_H).div_euclid(2);
                self.header_controls[position] = (
                    rect(join_x, join_y, join_w, ROSTER_JOIN_H),
                    rect(x + dx, y, w, ROSTER_HEADER_H),
                );
                self.roster_rows[position] = rect(x, y, columns.w, ROSTER_HEADER_H);
            } else {
                self.combos[position] = columns
                    .cells
                    .map(|(dx, w)| rect(x + dx, y + ROSTER_ROW_PAD, w, ROSTER_FACE_H));
                self.roster_rows[position] = rect(x, y, columns.w, ROSTER_ROW_H);
                // The full side badge inside the Side cell's face, at its left.
                let side = self.combos[position][SetupColumn::Country as usize];
                let vertical_offset = side_picture_vertical_offset(place);
                let side_picture = scale.derive_rect(side, |side| {
                    RectPx::new(
                        side.x + SIDE_PICTURE_AT,
                        side.y + vertical_offset,
                        SIDE_PICTURE_W,
                        side.h - 2,
                    )
                });
                self.side_picture[position] = side_picture;
                // The row's status in the gutter just left of the Player face
                // (the busy hourglass, else the host's or a ready player's
                // icon, as gamemd's room shows them before the name), then the
                // rank badge and the ping at the face's left, before the name.
                let player = self.combos[position][SetupColumn::Player as usize];
                let before = |slots: i32| {
                    scale.derive_rect(player, move |player| {
                        RectPx::new(player.x - slots * ROW_ICON_PITCH, player.y, ROW_ICON_W, player.h)
                    })
                };
                self.row_status[position] = before(3);
                self.row_rank[position] = before(2);
                // The online room hides the separate locale flag. Keep its
                // historic rect available for the shared layout API.
                self.row_flag[position] = scale.derive_rect(player, |player| {
                    RectPx::new(
                        player.x + 2 + ROW_ICON_STEP * 2,
                        player.y,
                        ROW_ICON_W,
                        player.h,
                    )
                });
                self.row_ping[position] = scale.derive_rect(player, |player| {
                    // The ping keeps the same scaled icon slot it had at the
                    // right of wide rows; only its position moves. At 800x600
                    // this is already the existing mini-icon position.
                    RectPx::new(player.x - ROW_ICON_PITCH, player.y, ROW_ICON_W, player.h)
                });
            }
        }
        // Each header's group: it and the rows under it, the entries up to
        // the next header's.
        for (position, place) in places.iter().enumerate().take(MODERN_SETUP_ROWS) {
            if !place.header {
                continue;
            }
            let end = places
                .iter()
                .filter(|next| next.header && next.item > place.item)
                .map(|next| next.item)
                .min()
                .unwrap_or(usize::MAX);
            let last = places
                .iter()
                .filter(|row| (place.item + 1..end).contains(&row.item))
                .map(|row| row.y + ROSTER_ROW_H)
                .max()
                .unwrap_or(place.y + ROSTER_HEADER_H);
            let columns = self.roster_columns.span(place.span);
            let (mx, my) = ROSTER_BOX_MARGIN;
            self.group_boxes[position] = Some(rect(
                columns.x - mx,
                place.y - my,
                columns.w + 2 * mx + ROSTER_BOX_RIGHT_EXTRA,
                last - place.y + 2 * my,
            ));
        }
    }
    /// VERA's roster: where the badge ([`SetupRowIcon::badge`]) of the
    /// player in Player cell `control` stands, in the left gutter beside the
    /// name. A busy hourglass takes this slot instead. `None` for a row
    /// without a badge or while busy.
    pub fn badge_rect(&self, view: &SetupView, control: u16) -> Option<RectPx> {
        let (SetupColumn::Player, row) = SetupColumn::decode(control)? else {
            return None;
        };
        let icon = view.row_icons.get(row)?.as_ref()?;
        icon.badge?;
        self.roster.then(|| self.row_rank[row])
    }
    /// VERA's roster: the status slot of a row: the busy hourglass, or the
    /// host's or a ready player's icon.
    pub fn status_rect(&self, row: usize) -> Option<RectPx> {
        self.roster.then(|| self.row_status[row])
    }
    /// VERA's roster: the country flag slot of a row, shown only when the
    /// room has a locale for it (country flags on).
    pub fn locale_flag_rect(&self, row: usize) -> Option<RectPx> {
        self.roster.then(|| self.row_flag[row])
    }
    /// VERA's roster: the ping's place at the right end of a row's name.
    pub fn ping_rect(&self, row: usize) -> Option<RectPx> {
        self.roster.then(|| self.row_ping[row])
    }
    /// In VERA's roster, the name starts just inside its field because the
    /// rank/status pictures and the optional signal icon live in the left
    /// gutter. The fixed signal slot keeps the name start the same in every
    /// row, whether or not ping data is available.
    pub fn name_inset(&self, _view: &SetupView, _row: usize) -> RectPx {
        RectPx::new(NAME_INSET, 0, 2, 0)
    }
    /// Make room for navigation only on an extended roster. Resource placement
    /// of all ordinary <=8-player dialogs remains unchanged.
    pub fn arrange_extended_rows(&mut self) {
        let scale = self.page.scale;
        for row in 0..MODERN_SETUP_ROWS {
            let shift = row as i32 * 2;
            let move_up = |rect| {
                scale.derive_rect(rect, |mut rect| {
                    rect.y -= shift;
                    rect
                })
            };
            for rect in &mut self.combos[row] {
                *rect = move_up(*rect);
            }
            self.flags[row] = move_up(self.flags[row]);
            self.acceptance[row] = move_up(self.acceptance[row]);
        }
    }
    pub fn control_rect(&self, id: u16) -> Option<RectPx> {
        if let Some((column, row)) = SetupColumn::decode(id) {
            return Some(self.combos[row][column as usize]);
        }
        // Only VERA's roster has headers; a group's Join is its button, the
        // whole of it the click target, and in older rooms its whole box.
        if let Some(row) = team_join_row(id) {
            return if self.roster {
                Some(self.header_controls[row].0)
            } else {
                self.group_boxes[row]
            };
        }
        if let Some(row) = team_add_ai_row(id) {
            return Some(self.header_controls[row].1);
        }
        if let Some(index) = CHECKBOXES.iter().position(|candidate| *candidate == id) {
            return Some(self.checkboxes[index]);
        }
        if let Some(index) = SESSION_CHECKBOXES
            .iter()
            .position(|candidate| *candidate == id)
        {
            return Some(self.session_checkboxes[index]);
        }
        if let Some(index) = OPTION_CAPTIONS
            .iter()
            .position(|candidate| *candidate == id)
        {
            return Some(self.option_labels[index].1);
        }
        if let Some(index) = ROOM_CHECKBOXES
            .iter()
            .position(|candidate| *candidate == id)
        {
            return Some(self.room_checkboxes[index]);
        }
        if let Some((_, rect)) = self
            .trackbars
            .iter()
            .find(|(candidate, _)| *candidate == id)
        {
            return Some(*rect);
        }
        match id {
            PREVIOUS_ROWS => Some(self.roster_navigation[0]),
            NEXT_ROWS => Some(self.roster_navigation[1]),
            CHAT => Some(self.chat),
            CHAT_LOG => Some(self.chat_log),
            EMOTE => self.emote,
            GAME_OPTIONS_OK => self.game_options.map(|popup| popup.ok),
            GAME_OPTIONS_PAGE => self.game_options.map(|popup| popup.page),
            VERA_PATHFINDING => self.game_options.map(|popup| popup.pathfinding),
            SUPERWEAPON_LIMIT_CAPTION => self.game_options.map(|_| self.superweapon_limit_label),
            TECH_LEVEL_CAPTION => self.game_options.map(|_| self.tech_level_label),
            CAMPAIGN_SERIES => Some(self.mode_label),
            CAMPAIGN_STAGE => Some(self.map_label),
            TEAM_MENU => self.team_menu,
            AUTO_READY => self.auto_ready,
            SEAT_MENU => self.seat_menu,
            MAP_OFFER_DOWNLOAD => Some(self.map_offer.button(0)),
            MAP_OFFER_BODY => Some(self.map_offer.body),
            MAP_OFFER_PROGRESS => Some(self.map_offer.progress_track()),
            crate::ui::shell::modal::control::OK => Some(self.notice_ok),
            MAP_OFFER_LEAVE => Some(self.map_offer.button(1)),
            _ => self.page.button_rect(id),
        }
    }
    /// The screen VERA's team bar's controls draw and take the pointer at:
    /// 78% of the shell's ([`Self::control_scale`]).
    pub fn team_bar_screen(&self) -> Option<(i32, i32)> {
        let window = self.page.scale.window();
        self.team_bar
            .map(|_| (window.w * 78 / 100, window.h * 78 / 100))
    }
    /// The scale `id`'s art draws and takes the pointer at: the team bar's
    /// trackbars at 78% of the shell's.
    pub fn control_scale(&self, id: u16) -> ShellScale {
        match self.team_bar_screen() {
            Some((w, h)) if matches!(id, TEAM_COUNT | ROOM_SIZE) => {
                crate::ui::shell::geom::shell_scale(w, h)
            }
            _ => self.page.scale,
        }
    }
    /// The list cell `id` of VERA's roster opens: on rows as tall as its
    /// own, as wide as its cell or, if wider, its widest text and any
    /// scrollbar.
    fn roster_list(&self, id: u16, combo: &SetupCombo, cap: usize) -> Option<ComboPopup> {
        let scale = self.page.scale;
        let face = self.control_rect(id)?;
        let row_h = scale.scale_rect(RectPx::new(0, 0, 0, ROSTER_ROW_H)).h;
        let mut popup =
            ComboPopup::new(face, scale, combo.choices.len(), cap, 0).with_row_height(row_h);
        let text_w = scale.scale_rect(RectPx::new(0, 0, combo.list_w, 0)).w;
        let bar_w = popup.scrollbar().map_or(0, |bar| bar.w);
        popup.rect.w = popup.rect.w.max(text_w + bar_w);
        // The team bar's lists would run past the status line under it, so
        // they open upward.
        if matches!(id, TEAM_MENU | SEAT_MENU)
            && popup.rect.y + popup.rect.h > self.page.status_help.y
        {
            popup.rect.y = face.y - 1 - popup.rect.h;
        }
        Some(popup)
    }
    /// The chat's text, as a share of the shell's own size: the roster's
    /// in VERA's room.
    pub fn chat_text_scale(&self) -> f32 {
        if self.roster { ROSTER_TEXT_SCALE } else { 1.0 }
    }
    /// The chat log's rows showing at once, at the chat's text size.
    pub fn chat_visible_rows(&self) -> usize {
        let metrics = ListMetrics::for_text(self.page.scale, self.chat_text_scale());
        ShellListGeometry::new(self.chat_log, 0, 0, metrics).visible_rows
    }
    /// Whether the chat drawer is open over the roster.
    pub fn chat_log_expanded(&self) -> bool {
        let resting_height = self
            .page
            .scale
            .scale_rect(RectPx::new(0, 0, 10, CHAT_LOG_REST_H))
            .h;
        self.chat_log.h > resting_height
    }
    /// VERA's roster's scroll geometry: its scrollbar shows when its
    /// entries do not all fit.
    pub fn roster_scroll(&self, view: &SetupView) -> Option<ShellListGeometry> {
        let (count, max_top) = view.roster_scroll;
        self.roster.then(|| {
            ShellListGeometry::with_visible_rows(
                self.roster_area,
                count,
                count - max_top,
                view.first_row,
                ListMetrics::scaled(self.page.scale),
            )
        })
    }
}

/// VERA's roster's scrollbar: a list whose rows are the places it scrolls
/// to ([`RosterScroll`]), hit only on its bar. Its `Top` is the place the
/// roster shows: the bar, the wheel and parking move it, the view reads it.
pub const ROSTER_SCROLL: u16 = 0x7F1A;
/// VERA's roster's whole area, a static that only says the pointer is over
/// the roster (the wheel scrolls it there), behind its cells.
pub const ROSTER_AREA: u16 = 0x7F1B;
/// The boxes over VERA's room in the shell controller, which take the
/// room's input while they are open.
pub const GAME_OPTIONS_BOX: DialogResourceId = DialogResourceId(GAME_OPTIONS);
pub const MAP_OFFER_BOX: DialogResourceId = DialogResourceId(MAP_OFFER_DOWNLOAD);
/// The shared message box (`0x005D3490`) over the room, which owns all
/// input while it runs.
pub const NOTICE_BOX: DialogResourceId = DialogResourceId(0xCE);

fn node(kind: NodeKind, id: u16) -> NodeSpec {
    NodeSpec::new(kind).id(i32::from(id))
}

/// The room's widgets in the order a press finds them (no two overlap but a
/// roster cell and its group's box, the cell first): the rows' combos, the
/// options, the buttons, the chat and the roster's scrollbar. Each owner-draw
/// checkbox toggles on the press (`0x006163A0`).
fn page_spec(dialog: SetupDialog) -> NodeSpec {
    let rows = 0..dialog.rows_per_page();
    let combos = rows.clone().flat_map(move |row| {
        let add_ai = dialog.modern.then(|| team_add_ai(row));
        SetupColumn::ALL
            .map(|column| column.control(row))
            .into_iter()
            .chain(add_ai)
    });
    // VERA's room: the host's team bar lists and a campaign room's series
    // and stage lists ([`SetupView::combos`]).
    let lists = [TEAM_MENU, SEAT_MENU, CAMPAIGN_SERIES, CAMPAIGN_STAGE]
        .into_iter()
        .filter(move |_| dialog.modern);
    let buttons = rows
        .map(team_join)
        .chain([PREVIOUS_ROWS, NEXT_ROWS, EMOTE])
        .chain(dialog.page().buttons().map(|button| button.id));
    let list = |id| {
        node(NodeKind::List, id)
            .with(Prop::RowCount, Value::Int(0))
            .with(Prop::TextInset, Value::Rect(RectPx::new(2, 0, 2, 0)))
    };
    let button = |id| match id {
        PREVIOUS_ROWS => node(NodeKind::Button, id).label("VERA:Previous"),
        NEXT_ROWS => node(NodeKind::Button, id).label("VERA:Next"),
        id => node(NodeKind::Button, id),
    };
    let help = tooltip_key(dialog, CHAT).unwrap_or_default();
    // VERA's room keeps its options in Game Options; Difficulty stays.
    let modern = dialog.modern;
    let native = move |ids: &'static [u16]| ids.iter().copied().filter(move |_| !modern);
    let trackbars = native(&OPTION_TRACKBARS).chain([DIFFICULTY, TEAM_COUNT, ROOM_SIZE]);
    NodeSpec::new(NodeKind::Dialog)
        // Put the transcript first in hit order: while it grows over roster
        // controls, clicks and scrollbar drags belong to the chat list.
        .child(list(CHAT_LOG))
        // A badge's status help names its player, over Join's box too; a
        // press goes through it.
        .child(icons_spec(dialog))
        .children(combos.chain(lists).map(|id| {
            let combo =
                node(NodeKind::Combo, id).with(Prop::OpenAnywhere, Value::Bool(dialog.modern));
            // VERA's roster's Start and Team cells centre their value.
            match SetupColumn::decode(id) {
                Some((SetupColumn::Start | SetupColumn::Team, _)) => {
                    combo.with(Prop::Align, centred())
                }
                _ => combo,
            }
        }))
        .children(option_spec(native(&CHECKBOXES), trackbars))
        .child(node(NodeKind::Checkbox, AUTO_READY).label("VERA:AutoReady").with(Prop::DisabledColor, Value::Rgba(vera20k_gui::Rgba(0x99, 0x99, 0, 0xFF))))
        .children(buttons.map(button))
        .child(node(NodeKind::Edit, CHAT).tooltip(&help))
        .child(list(ROSTER_SCROLL))
        .children(option_captions(native(&OPTION_CAPTIONS)))
        // The map preview `0x468`, a static that takes no press: VERA's
        // enlarged preview opens from a press on it (`preview_zoom`). It
        // shows only while it holds a picture.
        .child(crate::ui::shell::menu_page::hover_target(MAP_PREVIEW, ""))
        .child(node(NodeKind::Text, ROSTER_AREA).tooltip(""))
        // Each group's box takes a carried roster row (no press).
        .child(
            node(NodeKind::Panel, ROOM_BOXES).children((0..MODERN_SETUP_ROWS as u16).map(|row| {
                node(NodeKind::Text, GROUP_BOX + row).with(Prop::DropTarget, Value::Bool(true))
            })),
        )
        .child(node(NodeKind::Text, ROSTER_PAGE_LINE).with(Prop::Align, centred()))
        .children(painted_spec(dialog))
}

/// The rows' pictures: VERA's roster's badges, which hover with their
/// player's help, or gamemd's flags and status icons.
fn icons_spec(dialog: SetupDialog) -> NodeSpec {
    let rows = 0..dialog.rows_per_page() as u16;
    let icons = rows.flat_map(move |row| match dialog.modern {
        true => vec![
            // The side picture in the Side cell's face, from the same PCX
            // the classic room shows as its flag ([`SetupRowIcon::country`]).
            node(NodeKind::Image, ROW_FLAG + row).with(Prop::PressThrough, Value::Bool(true)),
            node(NodeKind::Image, BADGE + row)
                .tooltip("")
                .with(Prop::PressThrough, Value::Bool(true)),
            // The busy hourglass and the ping, which also name their player.
            node(NodeKind::Image, ROW_STATUS + row).with(Prop::PressThrough, Value::Bool(true)),
            node(NodeKind::Image, ROW_PING + row).with(Prop::PressThrough, Value::Bool(true)),
            // The member's country flag, in the slot after the rank badge.
            node(NodeKind::Image, ROW_COUNTRY + row).with(Prop::PressThrough, Value::Bool(true)),
        ],
        false => vec![
            node(NodeKind::Image, ROW_FLAG + row),
            node(NodeKind::Image, ROW_STATUS + row),
        ],
    });
    node(NodeKind::Panel, ROOM_ICONS).children(icons)
}

fn centred() -> Value {
    Value::Int(i32::from((ShellAlign::H_CENTER | ShellAlign::V_CENTER).0))
}

/// The room's painted statics ([`COLUMN_LABEL`]..): Text and Image nodes
/// that take no pointer, in panels in the order they paint, VERA's
/// roster's per-row ones for its rows and gamemd's flags for its own.
fn painted_spec(dialog: SetupDialog) -> impl Iterator<Item = NodeSpec> {
    let modern = dialog.modern;
    let rows = 0..dialog.rows_per_page() as u16;
    let align = |align: ShellAlign| Value::Int(i32::from(align.0));
    // Over VERA's roster, each narrow cell's label starts at its own field and
    // is squeezed only where its word is wider.
    let labels = (0..2 * LABELS.len() as u16).map(move |index| {
        node(NodeKind::Text, COLUMN_LABEL + index).with(Prop::Align, align(ShellAlign::NONE))
    });
    let headers = rows
        .clone()
        .filter(move |_| modern)
        .flat_map(move |row| [node(NodeKind::Text, HEADER_CAPTION + row)]);
    let bands = rows
        .filter(move |_| modern)
        .map(|row| node(NodeKind::Text, OWN_ROW + row));
    let notes =
        std::iter::once(node(NodeKind::Text, COOPERATIVE_TEXT).with(Prop::Align, Value::Int(0)))
            .chain((0..DIFFICULTY_WORDS.len() as u16).map(move |index| {
                let (key, _) = DIFFICULTY_WORDS[usize::from(index)];
                node(NodeKind::Text, DIFFICULTY_LABEL + index)
                    .label(key)
                    .with(Prop::Align, align(ShellAlign::H_CENTER))
            }));
    [
        node(NodeKind::Panel, ROOM_LABELS).children(labels),
        node(NodeKind::Panel, ROOM_HEADERS).children(headers),
        node(NodeKind::Panel, ROOM_BANDS).children(bands),
        node(NodeKind::Panel, ROOM_NOTES).children(notes),
        node(NodeKind::Panel, ROOM_TEAM_BAR).children([
            node(NodeKind::Text, TEAM_BAR_BOX),
            node(NodeKind::Text, TEAMS_CAPTION),
            node(NodeKind::Text, ROOM_SIZE_CAPTION),
        ]),
    ]
    .into_iter()
}

/// The room's painted nodes and the roster's boxes, found once when its
/// page is built ([`sync`]), so a frame paints them without a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoomNodes {
    pub root: Option<NodeId>,
    pub labels: Option<NodeId>,
    pub headers: Option<NodeId>,
    pub boxes: Option<NodeId>,
    pub bands: Option<NodeId>,
    pub icons: Option<NodeId>,
    pub notes: Option<NodeId>,
    pub team_bar: Option<NodeId>,
    pub page_line: Option<NodeId>,
    pub scroll: Option<NodeId>,
    pub chat: Option<NodeId>,
    pub emote: Option<NodeId>,
}

impl RoomNodes {
    /// `root`'s children by id, in one pass.
    fn find(gui: &Gui, root: NodeId) -> Self {
        let mut nodes = RoomNodes {
            root: Some(root),
            ..RoomNodes::default()
        };
        for &child in gui.tree().children(root).unwrap_or_default() {
            let Some(id) = gui.id_of(child).and_then(|id| u16::try_from(id).ok()) else {
                continue;
            };
            let slot = match id {
                ROOM_LABELS => &mut nodes.labels,
                ROOM_HEADERS => &mut nodes.headers,
                ROOM_BOXES => &mut nodes.boxes,
                ROOM_BANDS => &mut nodes.bands,
                ROOM_ICONS => &mut nodes.icons,
                ROOM_NOTES => &mut nodes.notes,
                ROOM_TEAM_BAR => &mut nodes.team_bar,
                ROSTER_PAGE_LINE => &mut nodes.page_line,
                ROSTER_SCROLL => &mut nodes.scroll,
                CHAT => &mut nodes.chat,
                EMOTE => &mut nodes.emote,
                _ => continue,
            };
            *slot = Some(child);
        }
        nodes
    }
}

/// The room's painted statics and their panels, which take no session
/// state ([`props`]).
fn painted(id: u16) -> bool {
    (COLUMN_LABEL..=ROOM_TEAM_BAR).contains(&id)
        || (HEADER_CAPTION..ROW_COUNTRY + MODERN_SETUP_ROWS as u16).contains(&id)
}

/// The column label `index` of `layout`'s, as the room words it: its key
/// (Side is a campaign's role), `None` where the room shows none (Team
/// without teams, a campaign's Colour, Start and Team).
pub fn column_label(
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    index: usize,
) -> Option<(&'static str, RectPx)> {
    let (key, rect) = *layout.labels.get(index)?;
    if !view.team_header && key == "GUI:Team" {
        return None;
    }
    let key = match (view.campaign, key) {
        (true, "GUI:Side") => "VERA:CampaignRole",
        (true, "GUI:Color" | "GUI:StartPosition" | "GUI:Team") => return None,
        _ => key,
    };
    Some((key, rect))
}

/// Where the room's painted static `id` stands while it shows (the outer
/// `None` for any other control).
fn painted_rect(
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    id: u16,
) -> Option<Option<RectPx>> {
    if matches!(
        id,
        ROOM_LABELS
            | ROOM_HEADERS
            | ROOM_BANDS
            | ROOM_ICONS
            | ROOM_NOTES
            | ROOM_BOXES
            | ROOM_TEAM_BAR
    ) {
        return Some(Some(RectPx::default()));
    }
    let bar = |caption: u16| {
        let shown = view
            .trackbars
            .iter()
            .any(|bar| bar.id == caption && bar.visible);
        layout.team_bar.filter(|_| view.team_bar() && shown)
    };
    let header = |row: usize| view.headers[row].as_ref().filter(|_| layout.roster);
    let icon = |row: usize| view.row_icons[row].as_ref();
    let rect = match id {
        ROSTER_PAGE_LINE => (view.pages.len() > 1).then_some(layout.roster_page_label),
        TEAM_BAR_BOX => layout.team_bar.filter(|_| view.team_bar()),
        TEAMS_CAPTION => bar(TEAM_COUNT).map(|_| layout.teams_label),
        ROOM_SIZE_CAPTION => bar(ROOM_SIZE).map(|_| layout.room_size_label),
        COOPERATIVE_TEXT => view
            .cooperative_description
            .as_ref()
            .map(|_| layout.cooperative_description),
        id if (COLUMN_LABEL..COLUMN_LABEL + 2 * LABELS.len() as u16).contains(&id) => {
            column_label(view, layout, usize::from(id - COLUMN_LABEL)).map(|(_, rect)| rect)
        }
        id if (DIFFICULTY_LABEL..DIFFICULTY_LABEL + DIFFICULTY_WORDS.len() as u16)
            .contains(&id) =>
        {
            let (_, x) = DIFFICULTY_WORDS[usize::from(id - DIFFICULTY_LABEL)];
            (view.cooperative || view.campaign)
                .then(|| layout.page.scale.scale_rect(RectPx::new(x, 190, 75, 20)))
        }
        id => {
            if let Some(row) = page_row(id, HEADER_CAPTION) {
                header(row).map(|_| layout.combos[row][0])
            } else if let Some(row) = page_row(id, OWN_ROW) {
                (layout.roster && icon(row).is_some_and(|icon| icon.local))
                    .then_some(layout.roster_rows[row])
            } else if let Some(row) = page_row(id, BADGE) {
                layout.badge_rect(view, SetupColumn::Player.control(row))
            } else if let Some(row) = page_row(id, ROW_FLAG) {
                icon(row)
                    // A spectator's Side shows the Observer flag
                    // (`obsi.pcx`) too, as the game room board asks.
                    .is_some_and(|icon| icon.country.is_some())
                    .then(|| {
                        if layout.roster {
                            layout.side_picture[row]
                        } else {
                            layout.flags[row]
                        }
                    })
            } else if let Some(row) = page_row(id, ROW_STATUS) {
                // A player is never busy and ready at once: the slot shows
                // the hourglass, else the host's or the accepted icon.
                if layout.roster {
                    icon(row)
                        .filter(|icon| icon.busy.is_some() || icon.host || icon.accepted)
                        .and_then(|_| layout.status_rect(row))
                } else {
                    icon(row).map(|_| layout.acceptance[row])
                }
            } else if let Some(row) = page_row(id, ROW_PING) {
                icon(row).and_then(|_| layout.ping_rect(row))
            } else if page_row(id, ROW_COUNTRY).is_some() {
                // Hide per-player flags in the room to reclaim name width.
                None
            } else {
                return None;
            }
        }
    };
    Some(rect)
}

/// The option trackbars' captions, statics that take no pointer.
fn option_captions(ids: impl Iterator<Item = u16>) -> impl Iterator<Item = NodeSpec> {
    ids.zip(OPTION_LABELS.map(|(_, key)| key)).map(|(id, key)| {
        node(NodeKind::Text, id)
            .label(key)
            .with(Prop::Align, Value::Int(0))
    })
}

/// Checkboxes and trackbars, Difficulty's without its value plaque.
fn option_spec(
    checkboxes: impl IntoIterator<Item = u16>,
    trackbars: impl IntoIterator<Item = u16>,
) -> impl Iterator<Item = NodeSpec> {
    let label = |id| {
        let native = CHECKBOXES.iter().zip(CHECKBOX_LABELS);
        let session = SESSION_CHECKBOXES.iter().zip(SESSION_CHECKBOX_LABELS);
        let room = ROOM_CHECKBOXES.iter().zip(ROOM_CHECKBOX_LABELS);
        native
            .chain(session)
            .chain(room)
            .find(|(known, _)| **known == id)
            .map_or("", |(_, key)| key)
    };
    let checkboxes = checkboxes
        .into_iter()
        .map(move |id| node(NodeKind::Checkbox, id).label(label(id)));
    let trackbars = trackbars.into_iter().map(|id| {
        node(NodeKind::Trackbar, id).with(Prop::ShowValue, Value::Bool(id != DIFFICULTY))
    });
    checkboxes.chain(trackbars)
}

/// VERA's Game Options box: both pages' options, its page button and its
/// OK; [`on_game_options_page`] shows one page's.
fn game_options_spec() -> NodeSpec {
    use crate::ui::skirmish_shell::game_options as labels;
    let checkboxes = CHECKBOXES
        .into_iter()
        .chain(SESSION_CHECKBOXES)
        .chain(ROOM_CHECKBOXES);
    let trackbars = OPTION_TRACKBARS
        .into_iter()
        .chain([TECH_LEVEL, SUPERWEAPON_LIMIT]);
    let caption = |id, key| {
        node(NodeKind::Text, id)
            .label(key)
            .with(Prop::Align, Value::Int(0))
    };
    NodeSpec::new(NodeKind::Dialog)
        .children(option_spec(checkboxes, trackbars))
        .child(node(NodeKind::Checkbox, VERA_PATHFINDING).label(game_options::PATHFINDING_LABEL))
        // Its caption names the page it turns to (`props`).
        .child(node(NodeKind::Button, GAME_OPTIONS_PAGE))
        // VERA's box closes on Enter or Escape as on OK.
        .child(
            node(NodeKind::Button, GAME_OPTIONS_OK)
                .label("GUI:OK")
                .with(Prop::Default, Value::Bool(true))
                .with(Prop::Cancel, Value::Bool(true)),
        )
        .children(option_captions(OPTION_CAPTIONS.into_iter()))
        .child(caption(TECH_LEVEL_CAPTION, labels::TECH_LEVEL_LABEL))
        .child(caption(
            SUPERWEAPON_LIMIT_CAPTION,
            labels::SUPERWEAPON_LIMIT_LABEL,
        ))
}

/// VERA's missing-map offer, in paint order: its text, Download (greyed
/// in [0xAC1CB4] while the map comes), Leave and the download bar.
fn map_offer_spec() -> NodeSpec {
    let grey = Value::Rgba(vera20k_gui::Rgba(0x9F, 0, 0, 0xFF));
    NodeSpec::new(NodeKind::Dialog)
        .child(node(NodeKind::Text, MAP_OFFER_BODY).with(Prop::Align, Value::Int(0)))
        .child(node(NodeKind::Button, MAP_OFFER_DOWNLOAD).with(Prop::DisabledColor, grey))
        .child(node(NodeKind::Button, MAP_OFFER_LEAVE))
        .child(node(NodeKind::Text, MAP_OFFER_PROGRESS))
}

/// Control `id`'s rect while it shows: a combo for a shown row (the team
/// bar's lists too), a trackbar the view shows, a header's Join while it has
/// one, Previous and Next on a roster of pages while they lead to
/// one, and VERA's roster's scrollbar.
fn control_rect(view: &SetupView, layout: &MultiplayerSetupLayout, id: u16) -> Option<RectPx> {
    if let Some(rect) = painted_rect(view, layout, id) {
        return rect;
    }
    let shows = match id {
        ROSTER_SCROLL | ROSTER_AREA => return layout.roster.then_some(layout.roster_area),
        id if (GROUP_BOX..GROUP_BOX + MODERN_SETUP_ROWS as u16).contains(&id) => {
            return layout.group_boxes[usize::from(id - GROUP_BOX)];
        }
        MAP_PREVIEW => return Some(layout.map_preview),
        PREVIOUS_ROWS | NEXT_ROWS => view.pages.len() > 1 && view.enabled(id),
        id if team_join_row(id).is_some() => view.header_button(id).is_some(),
        id if view.combo(id).is_some() => view.combo(id).is_some_and(|combo| combo.visible),
        id if layout.trackbars.iter().any(|(bar, _)| *bar == id) => {
            view.trackbars.iter().any(|bar| bar.id == id && bar.visible)
        }
        id => SetupColumn::decode(id).is_none() && team_add_ai_row(id).is_none(),
    };
    layout.control_rect(id).filter(|_| shows)
}

/// The room's chat log list under its page `root`.
fn chat_log_node(gui: &Gui, root: NodeId) -> Option<NodeId> {
    let children = gui.tree().children(root).ok()?;
    children
        .iter()
        .copied()
        .find(|node| gui.id_of(*node) == Some(i32::from(CHAT_LOG)))
}

/// Whether the chat log list shows its last row (or has nothing to scroll).
fn chat_log_at_bottom(gui: &Gui, log: NodeId) -> bool {
    match (gui.list_view(log), gui.list_geometry(log)) {
        (Some(view), Some(geometry)) => view.top >= geometry.max_top,
        _ => false,
    }
}

/// Builds the room's widgets under the controller's page dialog (made the
/// active dialog first with `activate`) and the boxes open over it, puts
/// them on `layout` and shows the session; closes a list whose row moved
/// away. The page's root.
pub fn sync(
    controller: &mut DialogController,
    ui: &MultiplayerSetupState,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    activate: bool,
) -> Option<NodeId> {
    let page = view.page().dialog;
    if controller.root_in(page).is_none() {
        if !activate {
            return None;
        }
        controller.ensure_active(page);
    }
    for (dialog, open) in [
        (GAME_OPTIONS_BOX, ui.game_options),
        (MAP_OFFER_BOX, ui.map_offer.is_some()),
        (NOTICE_BOX, ui.notice.is_some()),
    ] {
        match (open, controller.root_in(dialog)) {
            (true, None) => controller.push_modal(dialog),
            (false, Some(_)) => controller.close(dialog),
            _ => {}
        }
    }
    let scale = layout.page.scale;
    let room = view.dialog;
    let spec_page = move || page_spec(room);
    let notice = || {
        // The native 5D3490 box's OK takes Enter and Escape.
        let ok = crate::ui::shell::modal::control::OK;
        NodeSpec::new(NodeKind::Dialog).child(
            node(NodeKind::Button, ok)
                .with(Prop::Default, Value::Bool(true))
                .with(Prop::Cancel, Value::Bool(true)),
        )
    };
    let roots: [(DialogResourceId, &dyn Fn() -> NodeSpec); 4] = [
        (page, &spec_page),
        (GAME_OPTIONS_BOX, &game_options_spec),
        (MAP_OFFER_BOX, &map_offer_spec),
        (NOTICE_BOX, &notice),
    ];
    for (dialog, spec) in roots {
        let Some(root) = controller.root_in(dialog) else {
            continue;
        };
        controller.set_scale_in(dialog, scale);
        let gui = controller.gui_mut();
        let built = page_nodes::ensure_built(gui, root, spec);
        // A transcript showing its last row keeps showing it while the drawer
        // grows or shrinks; one scrolled up stays where the player left it.
        let following_log = (dialog == page)
            .then(|| chat_log_node(gui, root))
            .flatten()
            .filter(|log| chat_log_at_bottom(gui, *log));
        // The Game Options box shows its page's controls.
        let box_page = (dialog == GAME_OPTIONS_BOX).then_some(ui.game_options_page);
        page_nodes::sync_rects(gui, root, |id| {
            let rect = control_rect(view, layout, id)
                .filter(|_| box_page.is_none_or(|page| on_game_options_page(view, page, id)))?;
            // VERA's chat edit answers with its own rect: narrowed beside a
            // touch platform's send key, the native place otherwise.
            if dialog == page && id == CHAT {
                return Some(layout.chat_text(view.dialog));
            }
            Some(rect)
        });
        if let Some(log) = following_log
            && let Some(geometry) = gui.list_geometry(log)
        {
            let _ = gui.set(log, Prop::Top, Value::Int(geometry.max_top as i32));
        }
        let nodes: Vec<(NodeId, u16)> = gui
            .tree()
            .children(root)
            .map(|children| children.to_vec())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|node| Some((node, u16::try_from(gui.id_of(node)?).ok()?)))
            .collect();
        // The painted statics and their panels take no session state.
        for (node, id) in nodes.into_iter().filter(|(_, id)| !painted(*id)) {
            for (prop, value) in props(ui, view, layout, id) {
                let _ = gui.set(node, prop, value);
            }
            // The transcript's rows; its list keeps the view, following
            // new lines at the bottom.
            if dialog == page && id == CHAT_LOG {
                let _ = gui.log_rows(node, ui.chat.lines.len(), 0);
            }
        }
        if dialog == page {
            if built || ui.room_nodes.get().root != Some(root) {
                ui.room_nodes.set(RoomNodes::find(gui, root));
            }
            // gamemd's rooms show a row's flag by its country's PCX, each
            // row's flag first of its two pictures; VERA's roster shows the
            // Side cell's side picture from the same PCX.
            if let Some(icons) = ui.room_nodes.get().icons {
                let rows = view.row_icons.iter().take(room.rows_per_page());
                for (row, icon) in rows.enumerate() {
                    let flag_id = i32::from(ROW_FLAG + row as u16);
                    let flag = gui.tree().children(icons).ok().and_then(|children| {
                        children
                            .iter()
                            .copied()
                            .find(|node| gui.id_of(*node) == Some(flag_id))
                    });
                    match (flag, icon.as_ref().and_then(|icon| icon.country.as_deref())) {
                        (Some(flag), Some(country)) => {
                            page_nodes::set_node_text(gui, flag, Prop::Art, country);
                        }
                        (Some(flag), None) => {
                            page_nodes::set_node_text(gui, flag, Prop::Art, "");
                        }
                        (None, _) => {}
                    }
                }
            }
        }
        // The chat edit holds the room's focus from the start, its caret
        // blinking on from then.
        if built && dialog == page {
            controller.focus_control(page, Some(CHAT));
        }
    }
    let root = controller.root_in(page)?;
    // A list closes once its combo no longer takes it, or its row moved
    // away, so a pick never changes whoever took its place.
    if controller.top_id() == Some(page)
        && let Some((id, _)) = open_list(controller.gui())
        && !view.combo(id).is_some_and(|combo| {
            !view.locked
                && combo.visible
                && combo.enabled
                && ui.popup_row.is_none_or(|row| row == combo.row)
        })
    {
        controller.gui_mut().close_popup();
    }
    Some(root)
}

/// What control `id` shows of the session.
fn props(
    ui: &MultiplayerSetupState,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    id: u16,
) -> Vec<(Prop, Value)> {
    // VERA's roster scrolls under a lock too.
    let enabled = id == ROSTER_SCROLL || view.enabled(id);
    let mut props = vec![(Prop::Enabled, Value::Bool(enabled))];
    let scale = layout.page.scale;
    if let Some(combo) = view.combo(id) {
        // The rows its list shows before it scrolls; VERA's room shows its
        // Player and Add AI menus whole.
        let cap = match SetupColumn::decode(id) {
            Some((SetupColumn::Player, _)) if view.dialog.modern => 0,
            Some((column, _)) => column.visible_rows(),
            None if matches!(id, CAMPAIGN_SERIES | CAMPAIGN_STAGE) => {
                SetupColumn::Country.visible_rows()
            }
            None => 0,
        };
        props.extend([
            (Prop::RowCount, Value::Int(combo.choices.len() as i32)),
            (
                Prop::Selected,
                Value::Int(combo.selected.map_or(-1, |row| row as i32)),
            ),
            (Prop::VisibleRows, Value::Int(cap as i32)),
        ]);
        if layout.roster
            && let Some((column, row)) = SetupColumn::decode(id)
        {
            let opens = roster_cell_opens(combo);
            let random_face = combo
                .selected
                .and_then(|selected| combo.choices.get(selected))
                .is_some_and(|choice| match column {
                    SetupColumn::Color => choice.swatch.is_none(),
                    SetupColumn::Start => {
                        choice.value
                            == crate::skirmish_launch::LaunchStartPosition::Auto.shell_value()
                    }
                    _ => false,
                });
            if random_face {
                props.push((Prop::Align, centred()));
            }
            match column {
                SetupColumn::Player => {
                    // Keep the name clear of the status, rank and ping icons.
                    props.push((Prop::TextInset, Value::Rect(layout.name_inset(view, row))));
                }
                SetupColumn::Country
                    if view
                        .row_icons
                        .get(row)
                        .and_then(|icon| icon.as_ref())
                        .is_some_and(|icon| icon.country.is_some()) =>
                {
                    // Side text starts after the picture with a 3 px visual
                    // gap and stays clear of the arrow when the list opens.
                    props.push((
                        Prop::TextInset,
                        Value::Rect(RectPx::new(
                            SIDE_PICTURE_TEXT_INSET + 6,
                            0,
                            if opens { COMBO_ARROW_RESERVE + 3 } else { 0 },
                            0,
                        )),
                    ));
                }
                SetupColumn::Color | SetupColumn::Start | SetupColumn::Team if opens => {
                    // Values sit inside the field with a 3 px left pad and
                    // leave the native arrow reserve clear.
                    let left_pad = if column == SetupColumn::Start { 3 } else { 6 };
                    props.push((
                        Prop::TextInset,
                        Value::Rect(RectPx::new(left_pad, 0, COMBO_ARROW_RESERVE + 3, 0)),
                    ));
                }
                _ => {}
            }
        }
        // A colour row's swatch, by its colour index.
        let swatches = combo.choices.iter().map(|choice| {
            choice
                .swatch
                .map_or_else(String::new, |index| index.to_string())
        });
        props.push((Prop::Swatches, Value::Items(swatches.collect())));
        // VERA's roster draws a face on a cell that opens its list (the
        // native combo face): a press anywhere on it opens the list, and the
        // face shows what can be clicked. A cell with nothing else to choose
        // keeps the plain look, and any other press goes through to its
        // group's box. The team bar's and a campaign's lists always have
        // faces.
        // A cell that opens its list still carries the row for the host: the
        // press opens the list, and once the pointer leaves past the
        // threshold the row is dragged. A Player cell with nothing else to
        // choose (the host's own) still takes the press for the drag, but a
        // plain click on it opens no one-line list.
        if layout.roster {
            let opens = view.enabled(id) && roster_cell_opens(combo);
            let draggable = view.drag_rows.iter().any(|drag| drag.row == combo.row);
            let player = matches!(SetupColumn::decode(id), Some((SetupColumn::Player, _)));
            let drags = draggable && (opens || player);
            props.extend([
                (Prop::PressThrough, Value::Bool(!opens && !drags)),
                (Prop::OpenAnywhere, Value::Bool(opens)),
                (Prop::Draggable, Value::Bool(drags)),
                (Prop::DragThreshold, Value::Int(ROW_DRAG_START)),
            ]);
        }
        if layout.roster
            && let Some(list) = layout.roster_list(id, combo, cap)
        {
            props.extend([
                (Prop::RowHeight, Value::Int(list.row_height)),
                (Prop::PopupRect, Value::Rect(list.rect)),
            ]);
        }
    } else if id == AUTO_READY {
        // Always on, until the room option that lets the host turn it off.
        props.push((Prop::Checked, Value::Bool(true)));
    } else if id == VERA_PATHFINDING {
        props.push((Prop::Checked, Value::Bool(view.vera_pathfinding)));
        if let Some(popup) = layout.game_options {
            let hit = game_options::pathfinding_hit_rect(popup.pathfinding, scale);
            props.push((Prop::HitRect, Value::Rect(hit)));
        }
    } else if let Some(index) = CHECKBOXES.iter().position(|check| *check == id) {
        props.push((Prop::Checked, Value::Bool(view.checks[index])));
    } else if let Some(index) = SESSION_CHECKBOXES.iter().position(|check| *check == id) {
        props.push((Prop::Checked, Value::Bool(view.session_checks[index])));
    } else if let Some(index) = ROOM_CHECKBOXES.iter().position(|check| *check == id) {
        props.push((Prop::Checked, Value::Bool(view.room_checks[index])));
    } else if let Some(bar) = view.trackbars.iter().find(|bar| bar.id == id) {
        props.extend([
            (Prop::Min, Value::Int(bar.range.min)),
            (Prop::Max, Value::Int(bar.range.max)),
            (Prop::Step, Value::Int(bar.range.step)),
            (Prop::Pos, Value::Int(bar.value)),
        ]);
        if let Some((w, h)) = layout
            .team_bar_screen()
            .filter(|_| layout.control_scale(id) != scale)
        {
            props.push((Prop::ScaleScreen, Value::Rect(RectPx::new(0, 0, w, h))));
        }
    } else if id == CHAT_LOG {
        let row_h = ListMetrics::for_text(scale, layout.chat_text_scale()).row_h;
        // The rows and the top: `sync`'s log of the transcript.
        props.extend([
            (Prop::Selected, Value::Int(-1)),
            (Prop::RowHeight, Value::Int(row_h)),
        ]);
    } else if id == START
        && let Some(label) = &view.start_label
    {
        props.push((Prop::Label, Value::Text(label.clone())));
    } else if id == GAME_OPTIONS_PAGE {
        let label = ui.game_options_page.page_button_label();
        props.push((Prop::Label, Value::Text(label.into())));
    } else if id == ROSTER_SCROLL {
        let (count, max_top) = view.roster_scroll;
        let bar = layout
            .roster_scroll(view)
            .and_then(|roster| roster.scrollbar);
        // The node owns the place; `first_row` is its top read back within
        // the range the roster has now (`view`), written back so the bar
        // and the wheel work from it.
        props.extend([
            (Prop::RowCount, Value::Int(count as i32)),
            (Prop::VisibleRows, Value::Int((count - max_top) as i32)),
            (Prop::Top, Value::Int(view.first_row as i32)),
            (Prop::WheelStep, Value::Int(1)),
            (Prop::HitRect, Value::Rect(bar.unwrap_or_default())),
        ]);
    }
    // The map offer: Enter downloads unless it already does, Escape leaves;
    // keys meant for the chat just before it opened answer neither.
    if let Some(offer) = ui.map_offer.as_ref() {
        let keys = offer.takes_keys(Instant::now());
        match id {
            MAP_OFFER_DOWNLOAD => {
                props.push((Prop::Default, Value::Bool(keys && !offer.downloading)))
            }
            MAP_OFFER_LEAVE => props.push((Prop::Cancel, Value::Bool(keys))),
            _ => {}
        }
    }
    props
}

/// A left press at `x`, `y` on the room's top dialog: the widgets take it.
/// A press on the chat focuses it; a list the press opens belongs to its
/// row, and on VERA's roster the host may carry the row away from it.
pub fn press(
    controller: &mut DialogController,
    ui: &mut MultiplayerSetupState,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    x: i32,
    y: i32,
) {
    let before = open_list(controller.gui());
    // A press on the chat edit keeps its focus, its blink running on.
    controller.on_pointer_down(x, y);
    if before.is_none()
        && let Some((id, _)) = open_list(controller.gui())
        && let Some(combo) = view.combo(id)
        && layout.roster
    {
        ui.popup_row = Some(combo.row);
    }
}

/// The host's drag of a roster row on the room's page `page`, as its
/// widgets hold it: the row whose cell was pressed, the pointer, and while
/// it is carried the box under it that takes the row ([`SetupView::drop_group`]).
pub fn row_drag(controller: &DialogController, view: &SetupView) -> Option<RowDrag> {
    let page = view.page().dialog;
    if controller.top_id() != Some(page) {
        return None;
    }
    let gui = controller.gui();
    let drag = gui.drag()?;
    let row = view.combo(u16::try_from(gui.id_of(drag.node)?).ok()?)?.row;
    let target = drag
        .target
        .filter(|_| drag.carrying)
        .and_then(|node| gui.id_of(node))
        .and_then(|id| usize::try_from(id - i32::from(GROUP_BOX)).ok())
        .filter(|header| view.drop_group(row, *header).is_some());
    Some(RowDrag {
        row,
        at: drag.at,
        carrying: drag.carrying,
        target,
    })
}

/// The control of the top dialog `root` under the pointer: the one whose
/// status help shows (a disabled one too, and under an open list), or with
/// `press`, the one a press works.
/// The map preview and the roster's area are no controls: they only tell
/// the host where the pointer is.
pub fn control_at(gui: &Gui, root: NodeId, x: i32, y: i32, press: bool) -> Option<u16> {
    u16::try_from(gui.id_of(gui.hit_at(root, x, y, press)?)?)
        .ok()
        .filter(|id| !matches!(*id, MAP_PREVIEW | ROSTER_AREA))
}

/// The combo whose list is open over the room, and the list as the pointer
/// hits it.
pub fn open_list(gui: &Gui) -> Option<(u16, vera20k_gui::ComboDropDown)> {
    let node = gui.popup()?;
    Some((
        u16::try_from(gui.id_of(node)?).ok()?,
        gui.combo_drop_down(node)?,
    ))
}

/// What the room paints of its widgets: the buttons shown pushed, the
/// control a press at the pointer works (VERA's roster lights it), the open
/// list, and the scrollbar arrows held.
#[derive(Default)]
pub struct RoomLook {
    pressed: Vec<u16>,
    pub target: Option<u16>,
    pub open: Option<(u16, vera20k_gui::ComboDropDown)>,
    pub roster_scroll: Option<ListScrollPart>,
    pub chat_scroll: Option<ListScrollPart>,
    /// The notice's OK holds the pointer.
    pub notice_ok: bool,
}
impl RoomLook {
    /// Whether button `id` shows pushed: captured, the pointer still on it.
    pub fn pressed(&self, id: u16) -> bool {
        self.pressed.contains(&id)
    }
}

/// `target`: the control at the pointer a press works on the top dialog,
/// none while the host carries a row.
pub fn look(controller: &DialogController, view: &SetupView, target: Option<u16>) -> RoomLook {
    let gui = controller.gui();
    let page = view.page().dialog;
    let mut look = RoomLook {
        notice_ok: controller.pressed_node_in(NOTICE_BOX).is_some(),
        target,
        ..RoomLook::default()
    };
    for dialog in [page, GAME_OPTIONS_BOX, MAP_OFFER_BOX] {
        let held = controller
            .pressed_node_in(dialog)
            .filter(|node| controller.hovered_node_in(dialog) == Some(*node));
        look.pressed.extend(
            held.and_then(|node| gui.id_of(node))
                .and_then(|id| u16::try_from(id).ok()),
        );
    }
    let Some(root) = controller.root_in(page) else {
        return look;
    };
    look.open = (controller.top_id() == Some(page))
        .then(|| open_list(gui))
        .flatten();
    let scroll = |id: u16| {
        let node = gui.find_id(root, i32::from(id))?;
        gui.list_view(node)?.pressed
    };
    look.roster_scroll = scroll(ROSTER_SCROLL);
    look.chat_scroll = scroll(CHAT_LOG);
    look
}

/// What the session is asked to do for the room's widget event `event`,
/// with the Game Options box on `page`.
pub fn action(view: &SetupView, page: RoomBox, event: PageEvent) -> Option<SetupAction> {
    Some(match event {
        PageEvent::Activated(control) => match control {
            START => SetupAction::Start,
            ACCEPT => SetupAction::Accept,
            BACK => SetupAction::Back,
            CHOOSE_MAP => SetupAction::ChooseMap,
            EMOTE => SetupAction::Emote,
            PAGE => SetupAction::Page,
            PREVIOUS_ROWS => SetupAction::RosterPage { forward: false },
            NEXT_ROWS => SetupAction::RosterPage { forward: true },
            GAME_OPTIONS => SetupAction::GameOptions(Some(RoomBox::GameOptions)),
            GAME_OPTIONS_OK => SetupAction::GameOptions(None),
            GAME_OPTIONS_PAGE => SetupAction::GameOptions(Some(page.other_page())),
            LOBBY => SetupAction::Lobby,
            MAP_OFFER_DOWNLOAD => SetupAction::MapOffer { download: true },
            MAP_OFFER_LEAVE => SetupAction::MapOffer { download: false },
            control if team_join_row(control).is_some() => SetupAction::Join { control },
            _ => return None,
        },
        PageEvent::Toggled(VERA_PATHFINDING, on)
            if !view.enabled(VERA_PATHFINDING) || on == view.vera_pathfinding =>
        {
            return None;
        }
        PageEvent::Toggled(control, _) => SetupAction::Toggle { control },
        PageEvent::Picked(control, row) => SetupAction::Select {
            control,
            value: view
                .combo(control)?
                .choices
                .get(usize::try_from(row).ok()?)?
                .value,
        },
        PageEvent::Slid {
            id,
            value,
            final_: false,
        } => SetupAction::Trackbar { control: id, value },
        _ => return None,
    })
}

/// OwnerDraw__GetTooltipStringLabel6040B0 BC/BD and C2/C9 branches. Guest
/// controls retain their own help even while disabled; no invented fallback.
pub fn tooltip_key(dialog: SetupDialog, control: u16) -> Option<String> {
    if control == VERA_PATHFINDING {
        return Some(
            if dialog.wol() {
                "VERA:PathfindingOnlineHelp"
            } else {
                game_options::PATHFINDING_HELP
            }
            .into(),
        );
    }
    let host = dialog.host;
    if control == AUTO_READY {
        return Some("VERA:AutoReadyHelp".into());
    }
    if dialog.wol() {
        match control {
            BACK => return Some("STT:WOLNewGameCancel".into()),
            PAGE => return Some("STT:WOLPageButton".into()),
            EMOTE => return Some("STT:EmoteButton".into()),
            _ => {}
        }
    }
    let suffix = if let Some((column, _)) = SetupColumn::decode(control) {
        match column {
            SetupColumn::Player => "ComboPlayer",
            SetupColumn::Country => "ComboCountry",
            SetupColumn::Color => "ComboColor",
            SetupColumn::Start => "ComboStart",
            SetupColumn::Team => "ComboTeam",
        }
    } else {
        match control {
            SPEED => "SliderSpeed",
            CREDITS => "SliderCredits",
            UNITS => "SliderUnit",
            0x3E8 => "CBoxRedeploys",
            0x54E => "CBoxShortGame",
            0x69A => "CBoxSWAllowed",
            0x69D => "CBoxBuildOffAlly",
            0x54D => "CBoxCrates",
            CHAT => "EditInput",
            CHAT_LOG => "EditOutput",
            START => "ButtonGo",
            ACCEPT => "ButtonAccept",
            CHOOSE_MAP => "ButtonChooseMap",
            BACK => "ButtonBack",
            MAP_PREVIEW => "MapThumbnail",
            0x5A8 => "LabelScenario",
            0x6D2..=0x6D9 => "PictureAcceptance",
            0x6DA..=0x6E1 => "PictureFlag",
            _ => return None,
        }
    };
    Some(format!(
        "STT:{}{}",
        if host { "Host" } else { "Guest" },
        suffix
    ))
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn chat_drawer_animates_upward_and_reverses_smoothly() {
        let rest = RectPx::new(120, 420, 520, 96);
        let expanded = RectPx::new(120, 40, 520, 476);
        let halfway = interpolate_chat_log(rest, expanded, 0.5);
        assert!(halfway.h > rest.h && halfway.h < expanded.h);
        assert_eq!(halfway.y + halfway.h, rest.y + rest.h);

        let start = Instant::now();
        let mut ui = MultiplayerSetupState::default();
        ui.set_chat_log_expanded(true, start);
        assert_eq!(ui.chat_log_expansion_progress(start), 0.0);
        let mid = start + crate::util::time::Duration::from_millis(120);
        let progress = ui.chat_log_expansion_progress(mid);
        assert!(progress > 0.5 && progress < 1.0);
        ui.set_chat_log_expanded(false, mid);
        assert_eq!(ui.chat_log_expansion_progress(mid), progress);
        assert_eq!(
            ui.chat_log_expansion_progress(mid + crate::util::time::Duration::from_millis(240)),
            0.0
        );
    }

    fn dialog(host: bool, flavor: SetupFlavor, modern: bool) -> SetupDialog {
        SetupDialog {
            host,
            flavor,
            modern,
        }
    }

    /// The room's widgets in a fresh shell controller.
    fn widgets(
        ui: &MultiplayerSetupState,
        view: &SetupView,
        layout: &MultiplayerSetupLayout,
    ) -> DialogController {
        let mut controller = DialogController::default();
        sync(&mut controller, ui, view, layout, true);
        controller
    }

    /// The control of the top dialog at `x`, `y`: with `press`, the one a
    /// press works, else the one whose help shows.
    fn hit(controller: &DialogController, (x, y): (i32, i32), press: bool) -> Option<u16> {
        let root = controller.root_in(controller.top_id()?)?;
        control_at(controller.gui(), root, x, y, press)
    }

    #[test]
    fn ping_bars_follow_the_round_trip_thresholds() {
        assert_eq!(ping_level(None), 0, "unknown is all grey");
        assert_eq!(ping_level(Some(0)), 4);
        assert_eq!(ping_level(Some(79)), 4);
        assert_eq!(ping_level(Some(80)), 3);
        assert_eq!(ping_level(Some(149)), 3);
        assert_eq!(ping_level(Some(150)), 2);
        assert_eq!(ping_level(Some(249)), 2);
        assert_eq!(ping_level(Some(250)), 1);
        assert_eq!(ping_level(Some(u16::MAX)), 1);
    }

    #[test]
    fn host_room_heading_is_raised_two_pixels() {
        let layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let authored = layout_data::place("0xC2", layout.page.scale, 800, 600)
            .get(0x694)
            .expect("host heading");
        assert_eq!(layout.page.title.y, authored.y - 2);
    }

    #[test]
    fn the_room_looks_for_each_maps_briefing_once() {
        let mut room = MultiplayerSetupState::default();
        assert!(room.first_briefing_check("normandy.yrm"));
        assert!(!room.first_briefing_check("NORMANDY.YRM"), "the same map");
        assert!(room.first_briefing_check("tour.yrm"));
        assert!(
            !room.first_briefing_check("normandy.yrm"),
            "back to the first"
        );
    }

    #[test]
    fn the_host_can_start_after_its_room_rules_are_loaded() {
        let mut view = vera_room_view();
        view.start_rules_ready = false;
        assert!(!view.enabled(START));
        view.start_rules_ready = true;
        assert!(view.enabled(START));
    }

    /// A cell that opens its list still carries a draggable row: the press
    /// opens the list, and a pointer that leaves past the threshold drags the
    /// row instead. A faced cell used to lose the row.
    #[test]
    fn a_roster_row_that_opens_its_list_can_still_be_dragged() {
        let layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let row = 3u8;
        let id = SetupColumn::Player.control(usize::from(row));
        let mut view = vera_room_view();
        view.combos.push(SetupCombo {
            id,
            row,
            enabled: true,
            visible: true,
            selected: Some(0),
            choices: vec![
                SetupChoice {
                    value: 0,
                    text: "VERA:Open".into(),
                    swatch: None,
                    greyed: false,
                },
                SetupChoice {
                    value: 1,
                    text: "VERA:Closed".into(),
                    swatch: None,
                    greyed: false,
                },
            ],
            list_w: 0,
        });
        view.drag_rows.push(DragRow {
            row,
            group: SetupGroup::Players,
            may_watch: false,
        });
        assert!(roster_cell_faced(&view, view.combo(id).unwrap()));
        let props = props(&MultiplayerSetupState::default(), &view, &layout, id);
        assert!(
            props.contains(&(Prop::PressThrough, Value::Bool(false))),
            "the press opens the list: {props:?}"
        );
        assert!(
            props.contains(&(Prop::Draggable, Value::Bool(true))),
            "the row is carried once the pointer leaves: {props:?}"
        );
        assert!(
            props.contains(&(Prop::DragThreshold, Value::Int(ROW_DRAG_START))),
            "the click-to-drag threshold is set: {props:?}"
        );
    }

    /// The host's own row: its Player cell has only the host to choose, so
    /// it opens nothing, yet the press on the name must still carry the row.
    /// It used to pass the press through, so the host row could not be
    /// dragged.
    #[test]
    fn the_hosts_own_one_choice_name_cell_still_drags_its_row() {
        let layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let row = 0u8;
        let id = SetupColumn::Player.control(usize::from(row));
        let mut view = vera_room_view();
        view.combos.push(SetupCombo {
            id,
            row,
            enabled: true,
            visible: true,
            selected: Some(0),
            choices: vec![SetupChoice {
                value: 0,
                text: "Host".into(),
                swatch: None,
                greyed: false,
            }],
            list_w: 0,
        });
        view.drag_rows.push(DragRow {
            row,
            group: SetupGroup::Players,
            may_watch: true,
        });
        let props = props(&MultiplayerSetupState::default(), &view, &layout, id);
        assert!(props.contains(&(Prop::PressThrough, Value::Bool(false))), "{props:?}");
        assert!(props.contains(&(Prop::Draggable, Value::Bool(true))), "{props:?}");
        assert!(props.contains(&(Prop::OpenAnywhere, Value::Bool(false))), "{props:?}");
    }

    #[test]
    fn one_choice_roster_cells_stay_plain() {
        let view = vera_room_view();
        for column in [
            SetupColumn::Player,
            SetupColumn::Country,
            SetupColumn::Color,
            SetupColumn::Start,
            SetupColumn::Team,
        ] {
            let combo = SetupCombo {
                id: column.control(0),
                row: 0,
                enabled: false,
                visible: true,
                selected: Some(0),
                choices: vec![SetupChoice {
                    value: 0,
                    text: "Only choice".into(),
                    swatch: (column == SetupColumn::Color).then_some(0),
                    greyed: false,
                }],
                list_w: 0,
            };
            assert!(
                !roster_cell_faced(&view, &combo),
                "{column:?} has no choices to open and should stay plain"
            );
        }
    }

    #[test]
    fn roster_choice_cells_get_faces_and_room_for_their_values() {
        let columns = RosterColumns::new(RectPx::new(0, 0, 400, 0));
        for column in [SetupColumn::Color, SetupColumn::Start, SetupColumn::Team] {
            let (_, width) = columns.cells[column as usize];
            assert!(width >= 38, "{column:?} face is too narrow: {width}px");
        }
        let combo = SetupCombo {
            id: SetupColumn::Team.control(0),
            row: 0,
            enabled: false,
            visible: true,
            selected: Some(0),
            choices: vec![
                SetupChoice {
                    value: 0,
                    text: "A".into(),
                    swatch: None,
                    greyed: false,
                },
                SetupChoice {
                    value: 1,
                    text: "B".into(),
                    swatch: None,
                    greyed: false,
                },
            ],
            list_w: 0,
        };
        assert!(roster_cell_faced(&vera_room_view(), &combo));
    }

    #[test]
    fn roster_columns_move_width_from_player_to_side_without_moving_other_fields() {
        let columns = RosterColumns::across(0, ROSTER_W);
        let (team_x, team_w) = columns.cells[SetupColumn::Team as usize];
        assert!(
            team_x + team_w <= columns.w + 1,
            "Team should keep an inset from the group edge"
        );
        assert_eq!(columns.cells[SetupColumn::Player as usize], (52, 202));
        assert_eq!(columns.cells[SetupColumn::Country as usize], (258, 244));
        assert_eq!(columns.cells[SetupColumn::Color as usize], (506, 74));
        assert_eq!(columns.cells[SetupColumn::Start as usize], (584, 74));
        assert_eq!(columns.cells[SetupColumn::Team as usize], (662, 74));
        assert_eq!(columns.caption_w, 240);
        assert_eq!(columns.add_ai, (258, 155));
    }

    #[test]
    fn roster_team_field_and_add_ai_keep_room_at_both_scales() {
        let view = vera_room_view();
        let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let places = [
            RosterPlace {
                item: 0,
                y: ROSTER_TOP,
                header: true,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 1,
                y: ROSTER_TOP + ROSTER_HEADER_H,
                header: false,
                blank: false,
                first_in_group: true,
                last_in_group: true,
                span: RosterSpan::Full,
            },
        ];
        for (width, height, min_gap) in [(800, 600, 4), (1024, 768, 4), (1100, 825, 5), (1280, 720, 4), (1366, 768, 4), (1600, 900, 4), (1920, 1080, 4)] {
            let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, false);
            layout.arrange_roster(&places, &headers);
            let group = layout.group_boxes[0].unwrap();
            let team = layout.combos[1][SetupColumn::Team as usize];
            assert!(
                group.x + group.w - team.x - team.w >= min_gap,
                "{width}x{height}: Team field {team:?} should sit inside group {group:?}"
            );
            // The status slot before the name stays inside the box too, on
            // the narrowed 800x600 roster as well.
            let status = layout.status_rect(1).unwrap();
            assert!(status.x > group.x, "{width}x{height}: status {status:?} vs group {group:?}");
            let add_ai = layout.header_controls[0].1;
            assert!(
                add_ai.w >= 64,
                "{width}x{height}: Add AI face is too narrow: {add_ai:?}"
            );
        }
    }

    #[test]
    fn roster_only_pairs_when_each_column_is_at_least_400_pixels_wide() {
        let just_too_narrow = RosterColumns::across(0, 2 * 399 + ROSTER_PAIR_GAP);
        let exactly_wide_enough = RosterColumns::across(0, 2 * 400 + ROSTER_PAIR_GAP);
        assert!(!just_too_narrow.pairs());
        assert!(exactly_wide_enough.pairs());
    }

    #[test]
    fn roster_scrollbar_stays_beside_team_frames_and_chat_below_them() {
        for (width, height) in [(800, 600), (1280, 720)] {
            let mut layout = MultiplayerSetupLayout::new(
                dialog(true, SetupFlavor::Wol, true),
                width,
                height,
                true,
            );
            let mut headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] =
                std::array::from_fn(|_| None);
            headers[0] = Some(SetupHeader {
                group: SetupGroup::Team(0),
                member_colors: Vec::new(),
                caption: "Team A".into(),
                join: Some("Join".into()),
                join_help: None,
                join_enabled: true,
            });
            let places: Vec<_> = std::iter::once(RosterPlace {
                item: 0,
                y: ROSTER_TOP,
                header: true,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            })
            .chain((0..8).map(|row| RosterPlace {
                item: row + 1,
                y: ROSTER_TOP + ROSTER_HEADER_H + row as i32 * ROSTER_ROW_H,
                header: false,
                blank: false,
                first_in_group: true,
                last_in_group: false,
                span: RosterSpan::Full,
            }))
            .collect();
            layout.arrange_roster(&places, &headers);

            let mut view = vera_room_view();
            view.roster_scroll = (30, 22);
            let scroll = layout
                .roster_scroll(&view)
                .and_then(|geometry| geometry.scrollbar)
                .expect("30 entries need the reserved scrollbar");
            let frame = layout.group_boxes[0].expect("the Team A frame");
            let scale = layout.page.scale;
            let expected_frame_gap = scale
                .scale_rect(RectPx::new(0, 0, ROSTER_SCROLL_FRAME_GAP, 1))
                .w;
            assert!(
                scroll.x - (frame.x + frame.w) >= expected_frame_gap,
                "{width}x{height}: scrollbar should stay outside the team frame"
            );
            assert!(layout.chat_log.y >= frame.y + frame.h);
            assert!(layout.chat_log.x <= scroll.x);
        }
    }

    /// A header's Join button is as wide as its word (at least the minimum)
    /// and kept inside its group box, centred on the header.
    #[test]
    fn a_header_join_button_is_word_sized_and_inside_its_box() {
        let mut layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let mut headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let header = |join: &str| SetupHeader {
            group: SetupGroup::Team(0),
            member_colors: Vec::new(),
            caption: "Team A".into(),
            join: Some(join.into()),
            join_help: None,
            join_enabled: true,
        };
        headers[0] = Some(header("Join"));
        let places = [RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        }];
        layout.arrange_roster(&places, &headers);
        let short = layout.header_controls[0].0;
        let group = layout.group_boxes[0].expect("the header's box");
        assert_eq!(short.w, ROSTER_JOIN_MIN_W);
        assert_eq!(short.h, ROSTER_JOIN_H);
        assert_eq!(short.x + short.w, group.x + group.w - ROSTER_JOIN_INSET);
        assert_eq!(
            short.y + short.h / 2,
            ROSTER_TOP + ROSTER_HEADER_H / 2,
            "centred on the header"
        );
        headers[0] = Some(header("Warten beenden"));
        layout.arrange_roster(&places, &headers);
        assert!(
            layout.header_controls[0].0.w > short.w,
            "a long word widens it"
        );
    }

    /// The name inset stays the same with locale flags enabled because the
    /// room no longer draws player country flags.
    #[test]
    fn roster_names_keep_flag_space_for_the_player_name() {
        let layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let mut view = vera_room_view();
        let icon = |locale| SetupRowIcon {
            country: None,
            host: false,
            accepted: false,
            badge: None,
            busy: None,
            ai: false,
            ping_ms: None,
            locale,
            local: false,
        };
        view.row_icons[0] = Some(icon(Some(2)));
        view.row_icons[1] = Some(icon(None));
        view.country_flags = true;
        assert_eq!(layout.name_inset(&view, 0), layout.name_inset(&view, 1));
        assert_eq!(layout.name_inset(&view, 0).x, NAME_INSET);
        view.country_flags = false;
        assert_eq!(layout.name_inset(&view, 0).x, NAME_INSET);
    }

    #[test]
    fn chat_log_is_visible_at_reference_size_and_opens_upward_short_of_the_roster() {
        let dialog = dialog(true, SetupFlavor::Wol, true);
        for (width, height, responsive) in [(800, 600, false), (1024, 768, false), (1280, 720, true), (1366, 768, true), (1600, 900, true), (1920, 1080, true)] {
            let collapsed = MultiplayerSetupLayout::new(dialog, width, height, responsive);
            let expanded =
                MultiplayerSetupLayout::new_with_chat_log(dialog, width, height, responsive, true);

            let resting_log_h = collapsed
                .page
                .scale
                .scale_rect(RectPx::new(0, 0, 10, CHAT_LOG_REST_H))
                .h;
            // Rounded to a pixel: the frame spacing may take one off.
            assert!(collapsed.chat_log.h.abs_diff(resting_log_h) <= 1, "{width}x{height}: {} vs {resting_log_h}", collapsed.chat_log.h);
            // The open drawer is about twice the resting panel and keeps the
            // roster's upper half in view; it used to reach the roster top.
            let open_log_h = collapsed
                .page
                .scale
                .scale_rect(RectPx::new(0, 0, 10, CHAT_LOG_OPEN_H))
                .h;
            assert!(expanded.chat_log.h.abs_diff(open_log_h) <= 2, "{}", expanded.chat_log.h);
            assert!(expanded.chat_log.x >= expanded.roster_area.x);
            assert!(
                expanded.chat_log.x + expanded.chat_log.w
                    <= expanded.roster_area.x + expanded.roster_area.w
            );
            assert!(expanded.chat_log.y > expanded.roster_area.y + expanded.roster_area.h / 3);
            assert!(expanded.chat_log.y + expanded.chat_log.h < expanded.chat.y);
            assert_eq!(expanded.roster_bottom, collapsed.roster_bottom);
            assert_eq!(expanded.roster_area.h, collapsed.roster_area.h);
            assert!(expanded.roster_columns.w > 500);
            assert!(collapsed.chat_hover_area_contains(
                collapsed.chat.x + collapsed.chat.w / 2,
                collapsed.chat.y + collapsed.chat.h / 2,
            ));
            assert!(!collapsed.chat_hover_area_contains(0, 0));
            for layout in [&collapsed, &expanded] {
                let team_bar = layout.team_bar.expect("modern host team bar");
                // The box's top edge lines up with the resting chat log's.
                assert!(
                    team_bar.y.abs_diff(collapsed.chat_log.y) <= 1,
                    "{width}x{height}: team bar top {}, chat log top {}",
                    team_bar.y,
                    collapsed.chat_log.y
                );
                assert!(team_bar.x + team_bar.w <= layout.chat_log.x);
                // push_new_edit paints its frame 2px above and 3px below
                // the logical chat rect. Compare the team bar with that
                // visible edge, allowing one pixel for scaled rounding.
                let chat_frame = layout.page.scale.derive_rect(layout.chat, |chat| {
                    RectPx::new(chat.x - 2, chat.y - 2, chat.w + 5, chat.h + 5)
                });
                let team_bar_bottom = team_bar.y + team_bar.h;
                let chat_frame_bottom = chat_frame.y + chat_frame.h;
                assert!(
                    team_bar_bottom + 1 == chat_frame_bottom,
                    "team bar bottom {team_bar_bottom}, painted chat frame bottom {chat_frame_bottom}"
                );
            }
            assert!(expanded.chat_hover_area_contains(
                expanded.chat_log.x + expanded.chat_log.w / 2,
                expanded.chat_log.y + expanded.chat_log.h / 2,
            ));
            assert!(expanded.chat_hover_area_contains(
                expanded.chat.x + expanded.chat.w / 2,
                expanded.chat.y + expanded.chat.h / 2,
            ));
            assert!(!expanded.chat_hover_area_contains(0, 0));
        }
    }

    #[test]
    fn room_country_flag_image_is_hidden_even_when_locale_flags_are_available() {
        let mut view = vera_room_view();
        view.country_flags = true;
        view.row_icons[0] = Some(SetupRowIcon {
            country: None,
            host: false,
            accepted: false,
            badge: None,
            busy: None,
            ai: false,
            ping_ms: None,
            locale: Some(2),
            local: false,
        });
        let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        assert_eq!(control_rect(&view, &layout, ROW_COUNTRY), None);
    }

    /// VERA's roster shows the game's accepted icon in the status slot before
    /// a ready player's name, the slot the busy hourglass takes: a player is
    /// never both. A row that is neither ready nor busy leaves it empty.
    #[test]
    fn the_status_slot_shows_ready_or_busy_before_the_name() {
        let mut view = vera_room_view();
        let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        let mut icon = SetupRowIcon {
            country: None,
            host: false,
            accepted: true,
            badge: None,
            busy: None,
            ai: false,
            ping_ms: None,
            locale: None,
            local: false,
        };
        let status = layout.status_rect(0);
        view.row_icons[0] = Some(icon.clone());
        assert_eq!(control_rect(&view, &layout, ROW_STATUS), status);
        icon.accepted = false;
        icon.busy = Some(RoomBusy::ScoreScreen);
        view.row_icons[0] = Some(icon.clone());
        assert_eq!(control_rect(&view, &layout, ROW_STATUS), status);
        icon.busy = None;
        view.row_icons[0] = Some(icon);
        assert_eq!(control_rect(&view, &layout, ROW_STATUS), None);
        let player = layout.combos[0][SetupColumn::Player as usize];
        assert!(status.is_some_and(|slot| slot.x + slot.w <= player.x), "{status:?} {player:?}");
    }
    /// The host's team bar shows Auto-ready, checked and greyed, on its own
    /// row between the sliders and the lists; the lists stay inside the bar.
    #[test]
    fn the_host_team_bar_shows_auto_ready_checked_and_greyed() {
        let view = vera_room_view();
        let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        let bar = layout.team_bar.expect("host team bar");
        let check = layout.control_rect(AUTO_READY).expect("Auto-ready checkbox");
        let menu = layout.seat_menu.expect("host's list");
        assert!(check.y >= bar.y && check.y + check.h <= menu.y, "{check:?} {menu:?}");
        assert!(menu.y + menu.h <= bar.y + bar.h, "{menu:?} {bar:?}");
        assert!(!view.enabled(AUTO_READY));
        let props = props(&MultiplayerSetupState::default(), &view, &layout, AUTO_READY);
        assert!(props.contains(&(Prop::Checked, Value::Bool(true))), "{props:?}");
    }

    /// VERA's room greys Start until every person is ready, and the host's
    /// countdown runs five seconds, then says the match starts.
    #[test]
    fn start_waits_for_everyone_ready_and_its_countdown() {
        let mut view = vera_room_view();
        view.players_ready = false;
        assert!(!view.enabled(START));
        view.players_ready = true;
        assert!(view.enabled(START));

        let mut ui = MultiplayerSetupState::default();
        let start = Instant::now();
        assert!(ui.toggle_start_countdown(start));
        assert_eq!(ui.start_countdown_left(start), Some(START_COUNTDOWN_SECS));
        let almost = start + crate::util::time::Duration::from_millis(4_900);
        assert_eq!(ui.poll_start_countdown(almost).0, false);
        let due = start + crate::util::time::Duration::from_secs(START_COUNTDOWN_SECS);
        assert_eq!(ui.poll_start_countdown(due), (true, None));
        assert_eq!(ui.start_countdown_left(due), None);
        // A second press cancels a running countdown.
        assert!(ui.toggle_start_countdown(due));
        assert!(!ui.toggle_start_countdown(due));
        assert_eq!(ui.poll_start_countdown(due).0, false);

        // The chat counts every second down once: 5, 4, 3, 2, 1, then nothing.
        let mut told = Vec::new();
        assert!(ui.toggle_start_countdown(start));
        for tenth in 0..=55 {
            let now = start + crate::util::time::Duration::from_millis(tenth * 100);
            told.extend(ui.countdown_tick(now));
        }
        assert_eq!(told, [5, 4, 3, 2, 1]);
    }

    /// Signal occupies a fixed left slot without changing its scaled size:
    /// the 800x600 placement stays as-is, while wide layouts move the existing
    /// bars left of the name.
    #[test]
    fn roster_ping_uses_a_fixed_left_slot_at_every_size() {
        let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let places = [
            RosterPlace {
                item: 0,
                y: ROSTER_TOP,
                header: true,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 1,
                y: ROSTER_TOP + ROSTER_HEADER_H,
                header: false,
                blank: false,
                first_in_group: true,
                last_in_group: true,
                span: RosterSpan::Full,
            },
        ];
        let mut expected_name_inset = None;
        for (width, height) in [(800, 600), (1280, 720), (1920, 1080)] {
            let mut layout = MultiplayerSetupLayout::new(
                dialog(true, SetupFlavor::Wol, true),
                width,
                height,
                width >= 1280,
            );
            layout.arrange_roster(&places, &headers);
            let ping = layout.ping_rect(1).expect("the row's ping");
            let player = layout.combos[1][SetupColumn::Player as usize];
            // The last slot before the face, after the status and the rank.
            let after_rank = layout.page.scale.derive_rect(player, |player| {
                RectPx::new(player.x - ROW_ICON_PITCH, player.y, ROW_ICON_W, player.h)
            });
            assert_eq!(ping.x, after_rank.x, "{width}x{height}");
            assert_eq!(ping.y, player.y, "{width}x{height}");
            assert_eq!(ping.h, player.h, "{width}x{height}");
            assert_eq!(
                ping.w,
                layout
                    .page
                    .scale
                    .scale_rect(RectPx::new(0, 0, ROW_ICON_W, 0))
                    .w,
                "the ping keeps its normal scaled width at {width}x{height}"
            );
            let name_inset = layout.name_inset(&vera_room_view(), 1).x;
            assert_eq!(name_inset, NAME_INSET, "{width}x{height}");
            assert_eq!(expected_name_inset.get_or_insert(name_inset), &name_inset);
        }
    }

    #[test]
    fn roster_icon_slots_stay_on_the_row_at_scaled_size() {
        let view = vera_room_view();
        let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let places = [
            RosterPlace {
                item: 0,
                y: ROSTER_TOP,
                header: true,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 1,
                y: ROSTER_TOP + ROSTER_HEADER_H,
                header: false,
                blank: false,
                first_in_group: true,
                last_in_group: true,
                span: RosterSpan::Full,
            },
        ];
        for (width, height) in [(800, 600), (1100, 825)] {
            let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, false);
            layout.arrange_roster(&places, &headers);
            let player = layout.combos[1][SetupColumn::Player as usize];
            assert_eq!(
                layout.status_rect(1).unwrap().x,
                layout
                    .page
                    .scale
                    .derive_rect(player, |p| RectPx::new(p.x - 3 * ROW_ICON_PITCH, p.y, ROW_ICON_W, p.h))
                    .x
            );
            assert!(layout.row_rank[1].x < player.x);
            for icon in [
                layout.status_rect(1).unwrap(),
                layout
                    .badge_rect(&view, SetupColumn::Player.control(1))
                    .unwrap_or(layout.row_rank[1]),
                layout.locale_flag_rect(1).unwrap(),
            ] {
                assert_eq!(icon.y, player.y, "{width}x{height}: {icon:?} vs {player:?}");
                assert_eq!(icon.h, player.h, "{width}x{height}: {icon:?} vs {player:?}");
            }
        }
    }

    #[test]
    fn side_emblems_are_vertically_centered_in_group_cell_interiors() {
        let view = vera_room_view();
        let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let places = [
            RosterPlace {
                item: 0,
                y: ROSTER_TOP,
                header: true,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 1,
                y: ROSTER_TOP + ROSTER_HEADER_H,
                header: false,
                blank: false,
                first_in_group: true,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 2,
                y: ROSTER_TOP + ROSTER_HEADER_H + ROSTER_ROW_H,
                header: false,
                blank: false,
                first_in_group: false,
                last_in_group: false,
                span: RosterSpan::Full,
            },
            RosterPlace {
                item: 3,
                y: ROSTER_TOP + ROSTER_HEADER_H + 2 * ROSTER_ROW_H,
                header: false,
                blank: false,
                first_in_group: false,
                last_in_group: true,
                span: RosterSpan::Full,
            },
        ];
        let mut layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        layout.arrange_roster(&places, &headers);

        for (position, expected_offset) in [(1, 2), (2, 2), (3, 2)] {
            assert_eq!(
                layout.side_picture[position].y - layout.roster_rows[position].y,
                expected_offset,
                "row {position} should center its visible emblem inside the framed cell"
            );
        }
    }

    #[test]
    fn side_emblem_offsets_follow_each_visible_group_on_every_scroll_page() {
        let items: Vec<_> = (0..5)
            .flat_map(|_| {
                std::iter::once(RosterItem::Header(SetupGroup::Team(0))).chain(
                    std::iter::repeat_n(RosterItem::Row, 3)
                        .chain(std::iter::repeat_n(RosterItem::Blank, 2)),
                )
            })
            .collect();
        let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let view = vera_room_view();

        for (width, height) in [(800, 600), (1280, 720)] {
            let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, true);
            layout.fit_team_bar(view.dialog, true, true);
            let frame = layout.roster_frame();
            for top in 0..items.len() {
                let places = roster_page(&items, top, frame);
                layout.arrange_roster(&places, &headers);

                for (position, place) in places
                    .iter()
                    .enumerate()
                    .filter(|(_, place)| !place.header && !place.blank)
                {
                    let team = place.item / 6;
                    let group_rows: Vec<_> = places
                        .iter()
                        .filter(|row| !row.header && !row.blank && row.item / 6 == team)
                        .collect();
                    let first_y = group_rows.iter().map(|row| row.y).min().unwrap();
                    let last_y = group_rows.iter().map(|row| row.y).max().unwrap();
                    let first_row = place.first_in_group && place.y == first_y;
                    let last_row = place.last_in_group && place.y == last_y;
                    let _ = (first_row, last_row);
                    let row_offset = 2;
                    let expected_y = layout
                        .page
                        .scale
                        .scale_rect(RectPx::new(0, place.y + row_offset, 0, 0))
                        .y;
                    assert_eq!(
                        layout.side_picture[position].y, expected_y,
                        "{width}x{height}, page top {top}, team {team}, row {place:?}"
                    );
                }
            }
        }
    }

    /// The chat log keeps following its last row through a hover expansion
    /// and back, while a transcript the player scrolled up stays put.
    #[test]
    fn chat_log_follows_the_bottom_through_drawer_resizes() {
        let view = vera_room_view();
        let dialog = view.dialog;
        let resting = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, false, false);
        let drawer = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, false, true);
        let mut ui = MultiplayerSetupState::default();
        let mut controller = DialogController::default();
        sync(&mut controller, &ui, &view, &resting, true);
        let page = dialog.page().dialog;
        let log = controller.control(page, CHAT_LOG).expect("the chat log");
        for n in 0..40u16 {
            let line = crate::ui::lan_shell::LanChatLine {
                text: format!("line {n}").encode_utf16().collect(),
                color: 0,
            };
            ui.chat.append_message(
                line,
                400,
                |_| 10,
                crate::ui::lan_shell::log_to(controller.gui_mut(), Some(log)),
            );
        }
        let at_bottom = |controller: &DialogController| {
            let gui = controller.gui();
            let view = gui.list_view(log).expect("log view");
            let geometry = gui.list_geometry(log).expect("log geometry");
            (view.top, geometry.max_top)
        };
        let (top, max) = at_bottom(&controller);
        assert_eq!(top, max, "new lines follow the resting log");
        for layout in [&drawer, &resting, &drawer, &resting] {
            sync(&mut controller, &ui, &view, layout, true);
            let (top, max) = at_bottom(&controller);
            assert_eq!(top, max, "the log still shows its last row");
        }
        controller
            .gui_mut()
            .set(log, Prop::Top, Value::Int(3))
            .unwrap();
        for layout in [&drawer, &resting] {
            sync(&mut controller, &ui, &view, layout, true);
            assert_eq!(at_bottom(&controller).0, 3, "a scrolled-up log stays put");
        }
    }

    /// Only the drawer and its editor open the chat: the roster's cells above
    /// a resting drawer, even in its columns, do not.
    #[test]
    fn roster_cells_above_a_resting_drawer_do_not_open_it() {
        let dialog = dialog(true, SetupFlavor::Wol, true);
        let rest = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, true, false);
        let (x, over_roster) = (rest.chat_log.x + 10, rest.roster_area.y + 10);
        assert!(
            over_roster < rest.chat_log.y,
            "the roster lies above the drawer"
        );
        assert!(!rest.chat_hover_area_contains(x, over_roster));
        assert!(rest.chat_hover_area_contains(x, rest.chat_log.y + 2));
        assert!(rest.chat_hover_area_contains(x, rest.chat.y + 2));
    }

    /// The LAN room's chat row is the online room's: the same input, and the
    /// send key where the online room's emote button is, clear of the input.
    #[test]
    fn lan_chat_row_matches_the_online_room_at_every_size() {
        for (w, h) in [(800, 600), (1024, 768), (1280, 720), (1920, 1080)] {
            for host in [true, false] {
                let online =
                    MultiplayerSetupLayout::new(dialog(host, SetupFlavor::Wol, true), w, h, true);
                let lan_dialog = dialog(host, SetupFlavor::Lan, true);
                let lan = MultiplayerSetupLayout::new(lan_dialog, w, h, true);
                let at = format!("{w}x{h} host={host}");
                assert_eq!(lan.chat_log, online.chat_log, "{at}: log");
                assert_eq!(lan.chat_text(lan_dialog), online.chat, "{at}: input");
                assert_eq!(lan.chat_send(lan_dialog), online.emote, "{at}: send key");
                let input = lan.chat_text(lan_dialog);
                let key = lan.chat_send(lan_dialog).expect("the LAN send key");
                assert!(
                    input.x + input.w <= key.x,
                    "{at}: the key is clear of the input"
                );
            }
        }
    }

    /// Every seated row's Side cell gets its own side picture: the nodes are
    /// found by their id, not by a per-row count that assumed two icons.
    #[test]
    fn every_roster_row_shows_its_side_picture() {
        let mut view = vera_room_view();
        let rows = 4;
        for row in 0..rows {
            view.row_icons[row] = Some(SetupRowIcon {
                country: Some(format!("side{row}.pcx")),
                host: false,
                accepted: false,
                badge: None,
                busy: None,
                ai: false,
                ping_ms: None,
                locale: None,
                local: false,
            });
        }
        let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        let ui = MultiplayerSetupState::default();
        let mut controller = DialogController::default();
        sync(&mut controller, &ui, &view, &layout, true);
        let icons = ui.room_nodes.get().icons.expect("the icons panel");
        for row in 0..rows {
            let id = i32::from(ROW_FLAG + row as u16);
            let node = controller
                .gui()
                .tree()
                .children(icons)
                .expect("icon nodes")
                .iter()
                .copied()
                .find(|node| controller.gui().id_of(*node) == Some(id))
                .expect("the row's side picture node");
            let art = controller.gui().get(node, Prop::Art).ok().flatten();
            let expected = format!("side{row}.pcx");
            assert!(
                matches!(art, Some(Value::Text(text)) if text == &expected),
                "row {row}: {art:?}"
            );
        }
    }

    /// VERA's online room for its host, with nothing in it.
    fn vera_room_view() -> SetupView {
        SetupView {
            campaign: false,
            first_row: 0,
            row_count: 8,
            pages: vec![0],
            places: Vec::new(),
            page_len: 8,
            country_flags: false,
            roster_scroll: (0, 0),
            dialog: dialog(true, SetupFlavor::Wol, true),
            locked: false,
            short_game_locked: false,
            team_header: true,
            accept_enabled: false,
            start_rules_ready: true,
            players_ready: true,
            start_label: None,
            start_requested: false,
            combos: Vec::new(),
            trackbars: Vec::new(),
            checks: [false; 5],
            session_checks: [false; 5],
            room_checks: [false; 9],
            vera_pathfinding: true,
            row_icons: std::array::from_fn(|_| None),
            headers: std::array::from_fn(|_| None),
            lobby_enabled: false,
            drag_rows: Vec::new(),
            mode_label: String::new(),
            map_label: String::new(),
            selected_map_index: None,
            cooperative: false,
            cooperative_description: None,
        }
    }

    #[test]
    fn accept_prompt_flash_starts_off_stops_and_restarts_at_its_own_phase() {
        let mut ui = MultiplayerSetupState::default();
        let now = Instant::now();
        assert!(!ui.accept_highlight(true, now));
        assert!(ui.accept_highlight(true, now + std::time::Duration::from_millis(1000)));
        assert!(!ui.accept_highlight(false, now + std::time::Duration::from_millis(1500)));
        assert!(!ui.accept_highlight(true, now + std::time::Duration::from_millis(1600)));
        assert!(ui.accept_highlight(true, now + std::time::Duration::from_millis(2600)));
    }

    #[test]
    fn only_the_vera_room_relabels_customize_battle() {
        for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
            assert_eq!(
                dialog(true, flavor, true).button_label(CHOOSE_MAP),
                Some("VERA:ChooseMap")
            );
            assert_eq!(dialog(true, flavor, false).button_label(CHOOSE_MAP), None);
        }
        assert_eq!(
            dialog(true, SetupFlavor::Wol, true).button_label(START),
            None
        );
    }

    #[test]
    fn pathfinder_checkbox_shows_the_host_choice_and_only_the_host_can_toggle_it() {
        for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
            let mut view = vera_room_view();
            let page = RoomBox::GameOptions;
            let toggle =
                |view: &SetupView, on| action(view, page, PageEvent::Toggled(VERA_PATHFINDING, on));
            let ui = MultiplayerSetupState {
                game_options: true,
                ..Default::default()
            };
            for enabled in [true, false] {
                view.vera_pathfinding = enabled;
                view.dialog = dialog(true, flavor, true);
                assert_eq!(toggle(&view, enabled), None);
                assert_eq!(
                    toggle(&view, !enabled),
                    Some(SetupAction::Toggle {
                        control: VERA_PATHFINDING
                    })
                );
                view.locked = true;
                assert_eq!(toggle(&view, !enabled), None);
                view.locked = false;
                view.dialog = dialog(false, flavor, true);
                let help = if view.dialog.wol() {
                    "VERA:PathfindingOnlineHelp"
                } else {
                    game_options::PATHFINDING_HELP
                };
                assert_eq!(
                    tooltip_key(view.dialog, VERA_PATHFINDING).as_deref(),
                    Some(help)
                );
                assert_eq!(toggle(&view, !enabled), None);
                let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
                let controller = widgets(&ui, &view, &layout);
                let root = controller.root_in(GAME_OPTIONS_BOX).unwrap();
                let gui = controller.gui();
                let node = gui.find_id(root, i32::from(VERA_PATHFINDING)).unwrap();
                assert_eq!(
                    gui.get(node, Prop::Visible).unwrap(),
                    Some(&Value::Bool(true))
                );
                assert_eq!(
                    gui.get(node, Prop::Enabled).unwrap(),
                    Some(&Value::Bool(false))
                );
                assert_eq!(
                    gui.get(node, Prop::Checked).unwrap(),
                    Some(&Value::Bool(enabled))
                );
            }
        }
    }

    /// The open popup takes every press, over the room's rows too; closed,
    /// VERA's room has no options of its own, while the native room keeps
    /// them in place.
    #[test]
    fn game_options_popup_holds_the_room_options() {
        let popup_layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
        let popup = popup_layout.game_options.unwrap();
        // The checkboxes may cover the art; the trackbars and OK stay right
        // of it, and no page's controls overlap each other or its buttons.
        let overlap = |a: RectPx, b: RectPx| {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        };
        for page in [RoomBox::GameOptions, RoomBox::MoreOptions] {
            let rects: Vec<(u16, RectPx)> = game_options_controls(page)
                .into_iter()
                .chain([GAME_OPTIONS_PAGE, GAME_OPTIONS_OK])
                .map(|id| (id, popup_layout.control_rect(id).unwrap()))
                .collect();
            for (index, &(id, rect)) in rects.iter().enumerate() {
                let bar = OPTION_TRACKBARS.contains(&id)
                    || matches!(id, TECH_LEVEL | SUPERWEAPON_LIMIT | GAME_OPTIONS_OK);
                let left = if bar { 215 } else { 0 };
                assert!(
                    rect.x >= popup.dialog.x + left
                        && rect.x + rect.w <= popup.dialog.x + popup.dialog.w
                        && rect.y + rect.h <= popup.dialog.y + popup.dialog.h,
                    "{id:#x} at {rect:?}"
                );
                for &(other, beside) in &rects[index + 1..] {
                    assert!(!overlap(rect, beside), "{id:#x} overlaps {other:#x}");
                }
            }
        }
        let mut view = vera_room_view();
        let mut ui = MultiplayerSetupState {
            game_options: true,
            ..MultiplayerSetupState::default()
        };
        let mut controller = widgets(&ui, &view, &popup_layout);
        let center = |rect: RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        assert_eq!(
            hit(&controller, center(popup_layout.checkboxes[0]), false),
            Some(CHECKBOXES[0])
        );
        assert_eq!(hit(&controller, center(popup_layout.chat), false), None);
        // Each page takes presses on its own options only.
        let more = center(popup_layout.room_checkboxes[0]);
        assert_eq!(hit(&controller, more, false), None);
        ui.show_game_options(Some(RoomBox::MoreOptions));
        sync(&mut controller, &ui, &view, &popup_layout, true);
        assert_eq!(hit(&controller, more, false), Some(ROOM_CHECKBOXES[0]));
        assert_ne!(
            hit(&controller, center(popup_layout.checkboxes[0]), false),
            Some(CHECKBOXES[0])
        );
        // The team bar under the roster holds the Teams count, and the
        // host's Room size, Quick Team Setup and Bulk Seat Actions; a guest
        // has neither list.
        ui.show_game_options(None);
        for id in [TEAM_MENU, SEAT_MENU] {
            view.combos.push(SetupCombo {
                id,
                row: u8::MAX,
                enabled: true,
                visible: true,
                selected: Some(0),
                choices: Vec::new(),
                list_w: 0,
            });
        }
        for (id, range) in [
            (TEAM_COUNT, TrackbarRange::new(1, 15, 1)),
            (ROOM_SIZE, TrackbarRange::new(2, 30, 1)),
        ] {
            view.trackbars.push(SetupTrackbar {
                id,
                value: 2,
                range,
                enabled: true,
                visible: true,
            });
        }
        let bar = popup_layout.team_bar.unwrap();
        let roster = popup_layout.roster_area;
        let chat_log = popup_layout.chat_log;
        assert!(
            bar.x == roster.x
                && roster.y + roster.h < bar.y
                && bar.x + bar.w < chat_log.x
                && chat_log.y + chat_log.h <= popup_layout.chat.y
        );
        for id in [TEAM_COUNT, ROOM_SIZE, TEAM_MENU, SEAT_MENU] {
            let rect = popup_layout.control_rect(id).unwrap();
            assert!(
                rect.x >= bar.x
                    && rect.x + rect.w <= bar.x + bar.w
                    && rect.y >= bar.y
                    && rect.y + rect.h <= bar.y + bar.h,
                "{id:#x} at {rect:?}"
            );
            sync(&mut controller, &ui, &view, &popup_layout, true);
            assert_eq!(hit(&controller, center(rect), false), Some(id));
        }
        // At 800x600 Room size stacks under the Teams count, the two
        // trackbars in one column, and the lists stand side by side.
        let [teams, room, team_menu, seat_menu] = [TEAM_COUNT, ROOM_SIZE, TEAM_MENU, SEAT_MENU]
            .map(|id| popup_layout.control_rect(id).unwrap());
        assert!(teams.y < room.y && teams.x == room.x);
        // Their windows are half again as wide as the room's, with a frame.
        let small = popup_layout.control_scale(TEAM_COUNT);
        let base = small.base_rect(teams);
        assert!(
            base.w == TEAM_BAR_TRACKBAR_WINDOW.0
                && crate::ui::shell::trackbar_frames::drawn_trackbar_frame_slot(
                    true, base.w, base.h, small
                )
                .is_some()
        );
        assert!(team_menu.y == seat_menu.y && team_menu.x + team_menu.w < seat_menu.x);
        // Its art draws at 78% of the shell's size.
        assert_eq!(popup_layout.control_scale(TEAM_COUNT).factor(), 0.78);
        assert_eq!(popup_layout.control_scale(SPEED).factor(), 1.0);
        let mut guest =
            MultiplayerSetupLayout::new(dialog(false, SetupFlavor::Wol, true), 800, 600, false);
        assert_eq!(guest.control_rect(TEAM_MENU), None);
        assert_eq!(guest.control_rect(SEAT_MENU), None);
        // Without teams the host's bar keeps only Room size, on one line;
        // a guest's roster reaches the chat panel's reserved top edge.
        let mut no_teams = popup_layout.clone();
        no_teams.fit_team_bar(dialog(true, SetupFlavor::Wol, true), false, true);
        let room = no_teams.control_rect(ROOM_SIZE).unwrap();
        assert!(room.w > 0 && no_teams.team_bar.unwrap().y < room.y);
        let no_teams_bar = no_teams.team_bar.unwrap();
        assert!(
            room.x >= no_teams_bar.x && room.x + room.w <= no_teams_bar.x + no_teams_bar.w,
            "Room size {room:?} escapes team bar {no_teams_bar:?}"
        );
        assert!(room.y >= no_teams_bar.y && room.y + room.h <= no_teams_bar.y + no_teams_bar.h);
        let room_base = small.base_rect(room);
        let room_frame = small.scale_rect(RectPx::new(
            room_base.x - 2,
            room_base.y - 2,
            TEAM_BAR_TRACKBAR_WINDOW.0,
            TEAM_BAR_TRACKBAR_WINDOW.1,
        ));
        assert!(
            room_frame.x >= no_teams_bar.x
                && room_frame.x + room_frame.w <= no_teams_bar.x + no_teams_bar.w
                && room_frame.y >= no_teams_bar.y
                && room_frame.y + room_frame.h <= no_teams_bar.y + no_teams_bar.h,
            "Room size frame {room_frame:?} escapes team bar {no_teams_bar:?}"
        );
        assert_eq!(no_teams.control_rect(TEAM_COUNT).unwrap().w, 0);
        assert_eq!(no_teams.control_rect(TEAM_MENU), None);
        assert!(no_teams.control_rect(SEAT_MENU).is_some());
        // The host's box rises to the chat log's top either way.
        assert!(no_teams.team_bar.unwrap().h <= popup_layout.team_bar.unwrap().h);
        guest.fit_team_bar(dialog(false, SetupFlavor::Wol, true), false, false);
        assert_eq!(guest.team_bar, None);
        assert_eq!(
            guest.roster_bottom,
            guest.roster_limit.min(guest.roster_clip_bottom)
        );
        // VERA's missing-map offer takes every press until it is answered.
        ui.map_offer = Some(MapOffer {
            name: String::new(),
            message: String::new(),
            button_key: "VERA:Download",
            downloading: false,
            opened: Instant::now(),
        });
        sync(&mut controller, &ui, &view, &popup_layout, true);
        assert_eq!(hit(&controller, center(popup_layout.chat), false), None);
        assert_eq!(
            hit(&controller, center(popup_layout.map_offer.button(0)), false),
            Some(MAP_OFFER_DOWNLOAD)
        );
        ui.map_offer = None;
        sync(&mut controller, &ui, &view, &popup_layout, true);
        assert_ne!(
            hit(&controller, center(popup_layout.checkboxes[0]), false),
            Some(CHECKBOXES[0])
        );
        view.dialog = dialog(true, SetupFlavor::Wol, false);
        let native = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        assert!(native.game_options.is_none());
        let controller = widgets(&ui, &view, &native);
        assert_eq!(
            hit(&controller, center(native.checkboxes[0]), false),
            Some(CHECKBOXES[0])
        );
    }

    #[test]
    fn setup_controls_follow_original_resources_and_executed_relayout() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/lan_lobby.json",
        ))
        .unwrap();
        for case in corpus["setup_layouts"].as_array().unwrap() {
            // BC6 shares the fixture; ui::coop_score_shell owns its layout.
            if case["dialog"] == 0xBC6 {
                continue;
            }
            let dialog = SetupDialog {
                host: case["dialog"] == 0xBC,
                flavor: SetupFlavor::Lan,
                modern: false,
            };
            let layout = MultiplayerSetupLayout::new(
                dialog,
                case["width"].as_i64().unwrap() as i32,
                case["height"].as_i64().unwrap() as i32,
                false,
            );
            for child in case["children"].as_array().unwrap() {
                let id = child["id"].as_u64().unwrap() as u16;
                let Some(actual) = layout.control_rect(id) else {
                    continue;
                };
                // Co-op controls are repositioned by their active mode later;
                // this corpus is the common resource relayout only.
                if id == DIFFICULTY {
                    continue;
                }
                let a = child["rect"].as_array().unwrap();
                let mut native = RectPx::new(
                    a[0].as_i64().unwrap() as i32,
                    a[1].as_i64().unwrap() as i32,
                    a[2].as_i64().unwrap() as i32,
                    a[3].as_i64().unwrap() as i32,
                );
                if SetupColumn::decode(id).is_some() {
                    native.h = 24;
                }
                if id == CHAT {
                    native = RectPx::new(native.x + 1, native.y + 1, native.w - 2, native.h - 2);
                }
                assert_eq!(actual, native, "dialog{} control{id:#x}", case["dialog"]);
            }
        }
    }

    #[test]
    fn setup_help_uses_original_host_and_guest_control_tables() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/lan_lobby.json",
        ))
        .unwrap();
        for case in corpus["setup_help"].as_array().unwrap() {
            if case["dialog"] == 0xBC6 {
                continue;
            }
            assert_eq!(
                tooltip_key(
                    SetupDialog {
                        host: case["dialog"] == 0xBC,
                        flavor: SetupFlavor::Lan,
                        modern: false,
                    },
                    case["control"].as_u64().unwrap() as u16
                )
                .as_deref(),
                case["key"].as_str(),
                "{case}"
            );
        }
    }

    /// C2/C9 executed relayout and help tables
    /// (`tools/storage_oracle/wol_shell.json`).
    #[test]
    fn wol_setup_controls_and_help_follow_the_executed_c2_c9_tables() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/wol_shell.json",
        ))
        .unwrap();
        let parse_id = |key: &str| u16::from_str_radix(key.trim_start_matches("0x"), 16).ok();
        for (key, host) in [("0xC2", true), ("0xC9", false)] {
            let dialog = SetupDialog {
                host,
                flavor: SetupFlavor::Wol,
                modern: false,
            };
            let mut checked = 0;
            for (size, case) in corpus["layouts"][key]["sizes"].as_object().unwrap() {
                let (width, height) = size.split_once('x').unwrap();
                let layout = MultiplayerSetupLayout::new(
                    dialog,
                    width.parse().unwrap(),
                    height.parse().unwrap(),
                    false,
                );
                for (id, child) in case["controls"].as_object().unwrap() {
                    let Some(id) = parse_id(id) else {
                        continue;
                    };
                    let Some(actual) = layout.control_rect(id) else {
                        continue;
                    };
                    if id == DIFFICULTY {
                        continue;
                    }
                    let a = child["rect"].as_array().unwrap();
                    let mut native = RectPx::new(
                        a[0].as_i64().unwrap() as i32,
                        a[1].as_i64().unwrap() as i32,
                        a[2].as_i64().unwrap() as i32,
                        a[3].as_i64().unwrap() as i32,
                    );
                    if SetupColumn::decode(id).is_some() {
                        native.h = 24;
                    }
                    if id == CHAT {
                        native =
                            RectPx::new(native.x + 1, native.y + 1, native.w - 2, native.h - 2);
                    }
                    assert_eq!(actual, native, "{key} {size} control {id:#x}");
                    checked += 1;
                }
            }
            assert!(checked > 100, "{key}: {checked} controls compared");
            for (id, help) in corpus["help"][key].as_object().unwrap() {
                let Some(id) = parse_id(id) else {
                    continue;
                };
                assert_eq!(
                    tooltip_key(dialog, id).as_deref(),
                    help.as_str(),
                    "{key} control {id:#x}"
                );
            }
        }
    }

    #[test]
    fn setup_retains_native_row_identity_across_columns() {
        for row in 0..8 {
            for column in SetupColumn::ALL {
                assert_eq!(
                    SetupColumn::decode(column.control(row)),
                    Some((column, row))
                );
            }
        }
        assert_eq!(SetupColumn::decode(0x6A9), None);
    }
}
