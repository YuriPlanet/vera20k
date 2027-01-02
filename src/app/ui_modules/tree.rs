//! Client nodes (appendix 7.10) on the in-match [`vera20k_gui::Gui`]: who
//! may write which node (RFC 10, "Node ownership"), lookup by part name,
//! the cursor reference, and pointer routing into client events.
//!
//! - A node handle is a reference of kind 5: bits 48..52 hold 5, the low 48
//!   bits a local serial, counted apart from the simulation's handles. A
//!   handle names one node until it is removed; a node found again keeps
//!   its handle.
//! - Who made a node is its GUI [`Origin`]: the engine and the mod's
//!   `veraui.ini` ([`Origin::Host`], [`Origin::Layout`], [`Origin::Player`];
//!   the layout's added parts are nodes of the match's chrome named by the
//!   part, `input::chrome_input`), the mod module ([`MOD_MODULE`]), the map
//!   module ([`MAP_MODULE`]), the map's `[VeraUI]` parts ([`MAP_LAYOUT`]),
//!   and the player's co-pilot module ([`PLAYER_MODULE`]).
//! - The mod module reads, writes and removes any non-player node. Under
//!   `MapUI=overlay` the map module finds and reads any non-player node but
//!   writes and removes only the map's (`Refused` otherwise); under
//!   `MapUI=full` it has the mod's rights. The player's co-pilot module finds,
//!   reads, writes and removes only its own overlay nodes (`Refused`/
//!   `NotFound` otherwise), cannot create or set `Dismissable` nodes or
//!   `CaptureMapClick`, and mod/map modules cannot find, read, mutate or
//!   receive events from player co-pilot nodes.
//! - A mod module's top-level nodes go to [`Layer::Panels`]; the map's under
//!   `MapUI=overlay`, the map's `[VeraUI]` parts always, and the player's
//!   co-pilot nodes always go to [`Layer::Overlay`], drawn above the match
//!   interface. This tree places them ([`UiTree::layout`]) in screen pixels;
//!   the engine places its own.
//! - Without a player co-pilot loaded, each of the mod and map modules holds
//!   at most half of what the GUI admits of non-host origins
//!   ([`Origin::share`]). When a player co-pilot is loaded, it receives a
//!   bounded slice (`share / 6`, at least 1) and the mod and map modules
//!   split the remainder equally; a create past a source's cap is `Refused`.
//! - A module names a node it made once, with `client_set_bytes(Name)`
//!   (appendix 7.10): the name is unique among its source's nodes and
//!   `client_node_find` finds it first ([`UiTree::set_bytes`]).
//!
//! Pointer routing ([`UiTree::pointer_move`], [`UiTree::pointer_down`],
//! [`UiTree::pointer_up`], [`UiTree::key_escape`]) turns the pointer into
//! `Click`, `Hover`, `Dismiss` and `MapClick` (appendix 4.6) for the nodes
//! that ask for them (`Clickable`, `Hoverable`, `Dismissable`), and keeps
//! how the modules' and the map's buttons look under it
//! ([`UiTree::button_look`]): under the pointer, and held down by a left
//! press until its release, as the chrome's gadgets do.

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;

use crate::render::ui_pictures::{ArtFit, ArtPlay, UiPictures};
use vera20k_gui::{Gui, Layer, NodeId, NodeKind, Origin, Prop, Rect, Refused, Value};
use vera20k_wasm_ext::client::{
    CLIENT_CURSOR, REF_KIND_CLIENT_GLOBAL, REF_KIND_NODE, client_event, node_kind,
};
use vera20k_wasm_ext::{ClientEvent, Invalid, NodeInit, PROPERTIES, Source, Status};

use crate::rules::ini_parser::IniFile;
use crate::sim::ext_modules::MapUi;
use crate::ui::added_parts::{AddedKind, Holder, TextShows, TextValue};
use crate::ui::field_layout::{Hold, PartBox};
use crate::ui::match_layout::LayoutProblem;

/// The mod's client module's nodes.
pub(crate) const MOD_MODULE: Origin = Origin::External(1);
/// The map's client module's nodes.
pub(crate) const MAP_MODULE: Origin = Origin::External(2);
/// The map's `[VeraUI]` parts ([`UiTree::add_map_parts`]).
pub(crate) const MAP_LAYOUT: Origin = Origin::External(3);
/// The player's co-pilot client module's nodes (`Copilots/<name>.wasm`).
pub(crate) const PLAYER_MODULE: Origin = Origin::External(4);

/// Auto Commander sends literal English captions. Keep the original for
/// players whose installed language files predate these string-table keys.
pub(super) const AUTO_COMMANDER_BUTTONS: [(&str, &str); 12] = [
    ("Auto Commander: ON", "VERA:AutoCommanderOn"),
    ("Auto Commander: OFF", "VERA:AutoCommanderOff"),
    ("Settings", "VERA:AutoCommanderSettings"),
    ("Close", "VERA:AutoCommanderClose"),
    ("Build Base: ON", "VERA:AutoCommanderBuildOn"),
    ("Build Base: OFF", "VERA:AutoCommanderBuildOff"),
    ("Train Army: ON", "VERA:AutoCommanderTrainOn"),
    ("Train Army: OFF", "VERA:AutoCommanderTrainOff"),
    ("Fight & Attack: ON", "VERA:AutoCommanderFightOn"),
    ("Fight & Attack: OFF", "VERA:AutoCommanderFightOff"),
    ("Superweapons: ON", "VERA:AutoCommanderSuperweaponsOn"),
    ("Superweapons: OFF", "VERA:AutoCommanderSuperweaponsOff"),
];

/// Only the loaded co-pilot's own buttons get its translations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayerLabels {
    Original,
    AutoCommander,
}

impl PlayerLabels {
    fn for_file(file: &str) -> Self {
        if crate::util::mod_library::module_name(file)
            .is_some_and(|name| name.eq_ignore_ascii_case("Auto Commander"))
        {
            Self::AutoCommander
        } else {
            Self::Original
        }
    }

    fn button(self, text: &str) -> &str {
        if self == Self::Original {
            return text;
        }
        AUTO_COMMANDER_BUTTONS
            .iter()
            .find_map(|&(caption, key)| (caption == text).then_some(key))
            .unwrap_or(text)
    }
}

/// The nine `Hold` values (appendix 8.3, enum 21), by their number.
const HOLDS: [&str; 9] = [
    "TopLeft",
    "Top",
    "TopRight",
    "Left",
    "Middle",
    "Right",
    "BottomLeft",
    "Bottom",
    "BottomRight",
];

/// How far a place or a size may reach, in pixels, either way.
const FAR: i64 = 100_000;

/// A button's padding around its label, on each side (as a layout's added
/// button, `presentation::layout_parts`).
const BUTTON_PAD: (i32, i32) = (5, 2);

/// A bar's size when it is given none.
const BAR_SIZE: (i32, i32) = (100, 8);

/// What the pointer hits, top first: the map's overlay, the modules'
/// panels, then the engine's chrome (whose nodes a module found).
const POINTER_LAYERS: [Layer; 3] = [Layer::Overlay, Layer::Panels, Layer::Modal];

/// A node's kind as a client module sees it (appendix 7.10 `NodeKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Button,
    Row,
    Column,
    Image,
    Bar,
    List,
    /// An engine panel: a part that holds others or a cameo grid. Its
    /// common properties and `ItemTooltips` are what a module may write.
    Group,
    /// Any other engine node: its common properties alone.
    Other,
    /// Display properties attached to an object ([`Attached`]).
    Decoration,
    /// Points, lines, circles and text at cells ([`Attached`]).
    MapMarker,
}

impl Kind {
    /// `client_node_create`'s kind; `Err` for one no module creates.
    fn created(kind: i32) -> Result<Result<Self, Status>, Invalid> {
        Ok(Ok(match kind {
            node_kind::TEXT => Kind::Text,
            node_kind::BUTTON => Kind::Button,
            node_kind::ROW => Kind::Row,
            node_kind::COLUMN => Kind::Column,
            node_kind::IMAGE => Kind::Image,
            node_kind::BAR => Kind::Bar,
            node_kind::LIST => Kind::List,
            node_kind::DECORATION => Kind::Decoration,
            node_kind::MAP_MARKER => Kind::MapMarker,
            // Only INI makes a cameo grid.
            node_kind::CAMEO_GRID => return Ok(Err(Status::Unsupported)),
            other => return Err(Invalid(format!("node kind {other}"))),
        }))
    }

    /// An engine node's, by its GUI kind.
    fn of(kind: NodeKind) -> Self {
        match kind {
            NodeKind::Text => Kind::Text,
            NodeKind::Button => Kind::Button,
            NodeKind::Image => Kind::Image,
            NodeKind::Bar => Kind::Bar,
            NodeKind::List => Kind::List,
            NodeKind::Panel | NodeKind::Dialog => Kind::Group,
            _ => Kind::Other,
        }
    }

    fn gui(self) -> NodeKind {
        match self {
            Kind::Text => NodeKind::Text,
            Kind::Button => NodeKind::Button,
            Kind::Row
            | Kind::Column
            | Kind::Group
            | Kind::Other
            | Kind::Decoration
            | Kind::MapMarker => NodeKind::Panel,
            Kind::Image => NodeKind::Image,
            Kind::Bar => NodeKind::Bar,
            Kind::List => NodeKind::List,
        }
    }

    fn group(self) -> bool {
        matches!(self, Kind::Row | Kind::Column)
    }

    /// Drawn over the battlefield from its [`Attached`] (`field`), not laid
    /// out: its GUI node stays hidden and holds its handle and owner.
    fn attached(self) -> bool {
        matches!(self, Kind::Decoration | Kind::MapMarker)
    }
}

/// Whether a `Decoration`'s `Tint` and `HideAnchor` may restyle its anchor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum DecorationRestyle {
    /// Never restyle (`Source::Player` co-pilots and engine nodes).
    #[default]
    Never,
    /// Only under `[VeraWasm] MapUI=full` (`Source::Map`).
    MapFull,
    /// Always allowed (`Source::Mod`).
    Always,
}

/// What a `Decoration` or `MapMarker` shows (appendix 7.10), read by the
/// battlefield layer (`field`) and the radar.
#[derive(Debug, Clone, Default)]
pub(crate) struct Attached {
    /// `Anchor`: a decoration's object, a marker's cell (or object).
    pub(crate) anchor: i64,
    /// `X`, `Y`: pixels from the anchor.
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) visible: bool,
    /// `Tint` (`0xRRGGBB`): a decoration's local tint of its object, a
    /// marker's colour.
    pub(crate) tint: Option<u32>,
    /// `TintIntensity` (`fixed`, 1.0 full).
    pub(crate) intensity: i64,
    pub(crate) hide_anchor: bool,
    pub(crate) number: Option<i64>,
    pub(crate) label: String,
    pub(crate) art: String,
    /// `Anim`: an animation type played at the anchor on this screen alone.
    pub(crate) anim: String,
    /// `Items` of a marker: the cells its line runs through after the
    /// anchor.
    pub(crate) cells: Vec<(u16, u16)>,
    /// `Width` of a marker: a circle's radius in leptons, 0 for none.
    pub(crate) radius: i32,
    /// `Hold` of a marker: 0 battlefield and radar, 1 battlefield, 2 radar.
    pub(crate) place: u8,
    /// Whether this decoration's `Tint` and `HideAnchor` may restyle its
    /// object (`Source::Mod` always, `Source::Map` under `MapUI=full`,
    /// `Source::Player` never).
    pub(crate) restyle: DecorationRestyle,
}

/// Whose a node is (RFC 10, "Node ownership"), in lookup order after the
/// asking module's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    /// The engine's and the mod's `veraui.ini`.
    Engine,
    Mod,
    /// Stacked Multi-Mod `ui.wasm` layer (`Origin::External(100 + k)`).
    ModLayer(u8),
    Map,
    /// The local player's co-pilot module (`Copilots/<name>.wasm`).
    Player,
}

impl Owner {
    fn of(origin: Origin) -> Self {
        match origin {
            MOD_MODULE => Owner::Mod,
            Origin::External(n) if (100..132).contains(&n) => Owner::ModLayer((n - 100) as u8),
            MAP_MODULE | MAP_LAYOUT => Owner::Map,
            PLAYER_MODULE => Owner::Player,
            _ => Owner::Engine,
        }
    }

    fn for_slot_origin(origin: super::SlotOrigin) -> Self {
        match origin {
            super::SlotOrigin::Mod(0) => Owner::Mod,
            super::SlotOrigin::Mod(k) => Owner::ModLayer(k),
            super::SlotOrigin::Map => Owner::Map,
            super::SlotOrigin::Player => Owner::Player,
        }
    }

    #[cfg(test)]
    fn source(source: Source) -> Self {
        Self::for_slot_origin(super::SlotOrigin::of_source(source))
    }
}

fn slot_origin_of(origin: Origin) -> Option<super::SlotOrigin> {
    match origin {
        MOD_MODULE => Some(super::SlotOrigin::Mod(0)),
        Origin::External(n) if (100..132).contains(&n) => {
            Some(super::SlotOrigin::Mod((n - 100) as u8))
        }
        MAP_MODULE => Some(super::SlotOrigin::Map),
        PLAYER_MODULE => Some(super::SlotOrigin::Player),
        _ => None,
    }
}

/// The node properties of appendix 7.10, by their names in
/// [`PROPERTIES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeProp {
    Name,
    Label,
    Art,
    X,
    Y,
    Width,
    Height,
    Hold,
    Gap,
    Visible,
    Enabled,
    Dismissable,
    Clickable,
    Hoverable,
    Items,
    ItemProgress,
    ItemTooltips,
    Fill,
    /// A text's black underlay over the battlefield (1, the default) or
    /// none (0).
    Backdrop,
    /// `Decoration`'s and `MapMarker`'s.
    Anchor,
    Tint,
    TintIntensity,
    HideAnchor,
    Number,
    Anim,
    /// `Palette`: not drawn (`later`).
    Palette,
    /// An image's or a button's picture file's animation (0.4.0): the frame
    /// shown, the frame count, the speed in percent and whether it loops.
    ArtFrame,
    ArtFrames,
    ArtSpeed,
    ArtLoop,
    /// A left press takes hold of the node until the button comes up
    /// ([`Drag`]).
    Draggable,
    /// An image's or a button's picture fills the node.
    ArtFit,
}

/// The cursor's properties (appendix 7.10, client global 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CursorProp {
    X,
    Y,
    Cell,
    CaptureMapClick,
}

/// A property ID's name; `Invalid` out of the table.
fn prop_name(prop: i32) -> Result<&'static str, Invalid> {
    usize::try_from(prop)
        .ok()
        .and_then(|index| PROPERTIES.get(index))
        .copied()
        .ok_or_else(|| Invalid(format!("property {prop}")))
}

fn node_prop(prop: i32) -> Result<Option<NodeProp>, Invalid> {
    Ok(Some(match prop_name(prop)? {
        "Name" => NodeProp::Name,
        "Label" => NodeProp::Label,
        "Art" => NodeProp::Art,
        "X" => NodeProp::X,
        "Y" => NodeProp::Y,
        "Width" => NodeProp::Width,
        "Height" => NodeProp::Height,
        "Hold" => NodeProp::Hold,
        "Gap" => NodeProp::Gap,
        "Visible" => NodeProp::Visible,
        "Enabled" => NodeProp::Enabled,
        "Dismissable" => NodeProp::Dismissable,
        "Clickable" => NodeProp::Clickable,
        "Hoverable" => NodeProp::Hoverable,
        "Items" => NodeProp::Items,
        "ItemProgress" => NodeProp::ItemProgress,
        "ItemTooltips" => NodeProp::ItemTooltips,
        "Fill" => NodeProp::Fill,
        "Backdrop" => NodeProp::Backdrop,
        "Anchor" => NodeProp::Anchor,
        "Tint" => NodeProp::Tint,
        "TintIntensity" => NodeProp::TintIntensity,
        "HideAnchor" => NodeProp::HideAnchor,
        "Number" => NodeProp::Number,
        "Anim" => NodeProp::Anim,
        "Palette" => NodeProp::Palette,
        "ArtFrame" => NodeProp::ArtFrame,
        "ArtFrames" => NodeProp::ArtFrames,
        "ArtSpeed" => NodeProp::ArtSpeed,
        "ArtLoop" => NodeProp::ArtLoop,
        "Draggable" => NodeProp::Draggable,
        "ArtFit" => NodeProp::ArtFit,
        _ => return Ok(None),
    }))
}

fn cursor_prop(prop: i32) -> Result<Option<CursorProp>, Invalid> {
    Ok(Some(match prop_name(prop)? {
        "X" => CursorProp::X,
        "Y" => CursorProp::Y,
        "Cell" => CursorProp::Cell,
        "CaptureMapClick" => CursorProp::CaptureMapClick,
        _ => return Ok(None),
    }))
}

/// What a reference names here.
enum Target {
    Node(u64),
    Cursor,
    /// Another client global (camera, local settings): not this tree's.
    OtherGlobal,
}

const PAYLOAD: i64 = (1 << 48) - 1;

fn target(reference: i64) -> Option<Target> {
    let payload = reference & PAYLOAD;
    match (reference >> 48) & 0x1F {
        REF_KIND_NODE if payload != 0 && reference < (1 << 53) => {
            Some(Target::Node(payload as u64))
        }
        REF_KIND_CLIENT_GLOBAL if payload == CLIENT_CURSOR => Some(Target::Cursor),
        REF_KIND_CLIENT_GLOBAL => Some(Target::OtherGlobal),
        _ => None,
    }
}

fn handle(serial: u64) -> i64 {
    (REF_KIND_NODE << 48) | (serial as i64 & PAYLOAD)
}

/// A cell reference (kind 2, `x << 16 | y`).
fn cell_ref((x, y): (u16, u16)) -> i64 {
    (2 << 48) | (i64::from(x) << 16) | i64::from(y)
}

/// Where a node this tree places sits (appendix 7.10 `Hold`, `X`, `Y`,
/// `Width`, `Height`): as a layout's added part, `None` its own size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Place {
    /// An index of [`HOLDS`].
    hold: u8,
    x: i32,
    y: i32,
    width: Option<i32>,
    height: Option<i32>,
}

impl Place {
    fn from_box(place: PartBox) -> Self {
        let hold = HOLDS
            .iter()
            .position(|name| Hold::named(name) == Some(place.hold))
            .unwrap_or(0) as u8;
        Self {
            hold,
            x: place.x,
            y: place.y,
            width: place.width,
            height: place.height,
        }
    }

    /// Its rect in `area` at size `size`.
    fn rect_in(self, area: Rect, size: (i32, i32)) -> Rect {
        let [x, y, w, h] = PartBox {
            hold: Hold::named(HOLDS[usize::from(self.hold)]).unwrap_or_default(),
            x: self.x,
            y: self.y,
            width: Some(size.0),
            height: Some(size.1),
        }
        .in_area([area.x, area.y, area.w, area.h]);
        Rect::new(x, y, w, h)
    }
}

/// What gives a node its `Dismiss` (appendix 7.10 `Dismissable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dismissal {
    Never = 0,
    /// A press outside it, which goes no further, and Esc.
    PressOrEscape = 1,
    /// Esc alone: a panel that stays while the player plays on.
    Escape = 2,
}

/// One node a module holds a handle to.
#[derive(Debug, Clone)]
struct Record {
    node: NodeId,
    kind: Kind,
    owner: Owner,
    /// Placed by this tree ([`UiTree::layout`]): a module's node or a map's
    /// part. The engine places the rest.
    placed: bool,
    place: Place,
    gap: i32,
    clickable: bool,
    hoverable: bool,
    draggable: bool,
    dismissable: Dismissal,
    /// A text over the battlefield stands on black (appendix 7.10
    /// `Backdrop`).
    backdrop: bool,
    /// A map's text part's `Value=`, kept up to date by the layout until a
    /// module writes its `Label`.
    value: Option<TextValue>,
    /// A map's button part's `Command=`: a click gives it too
    /// ([`UiTree::take_commands`]).
    command: Option<String>,
    /// `ItemTooltips`, one `typeName=extra text` per line.
    item_tooltips: String,
    /// A list's row height at the last layout; 0 before one.
    row_height: i32,
    /// A decoration's or marker's display.
    attached: Option<Box<Attached>>,
    /// How an image or a button plays its picture file's animation
    /// (`ArtSpeed`, `ArtLoop`, `ArtFrame`; `render::ui_pictures`).
    art_play: ArtPlay,
    /// Its `ArtEnded` was given: it played once to its last frame.
    art_ended: bool,
    /// How its picture sits on it.
    art_fit: ArtFit,
    /// `Tint` (`0xRRGGBB`): the colour it draws in instead of the side's.
    tint: Option<u32>,
}

impl Record {
    fn new(node: NodeId, kind: Kind, owner: Owner, placed: bool) -> Self {
        Self {
            node,
            kind,
            owner,
            placed,
            place: Place::default(),
            gap: 0,
            // A button takes clicks unless told otherwise (appendix 7.10).
            clickable: kind == Kind::Button,
            hoverable: false,
            draggable: false,
            dismissable: Dismissal::Never,
            backdrop: true,
            value: None,
            command: None,
            item_tooltips: String::new(),
            row_height: 0,
            attached: kind.attached().then(|| {
                Box::new(Attached {
                    visible: true,
                    restyle: match owner {
                        Owner::Mod | Owner::ModLayer(_) => DecorationRestyle::Always,
                        Owner::Map => DecorationRestyle::MapFull,
                        Owner::Player | Owner::Engine => DecorationRestyle::Never,
                    },
                    ..Attached::default()
                })
            }),
            art_play: ArtPlay::from(0),
            art_ended: false,
            art_fit: ArtFit::Own,
            tint: None,
        }
    }

    /// Whether it draws in a colour its `Tint` may say: a text, a button, a
    /// bar or a list this tree places.
    fn inked(&self) -> bool {
        self.placed && matches!(self.kind, Kind::Text | Kind::Button | Kind::Bar | Kind::List)
    }

    /// Whether it plays a picture file's animation: an image or a button.
    fn plays_art(&self) -> bool {
        matches!(self.kind, Kind::Image | Kind::Button)
    }
}

/// Node `node`'s `Art`, when it names one.
fn art_name(gui: &Gui, node: NodeId) -> Option<&str> {
    match gui.get(node, Prop::Art) {
        Ok(Some(Value::Text(name))) if !name.is_empty() => Some(name.as_str()),
        _ => None,
    }
}

/// The handles given out: serial to record, and each node's serial.
#[derive(Debug, Default)]
struct Table {
    records: BTreeMap<u64, Record>,
    by_node: HashMap<NodeId, u64>,
    next: u64,
}

impl Table {
    fn add(&mut self, record: Record) -> u64 {
        self.next += 1;
        let serial = self.next;
        self.by_node.insert(record.node, serial);
        self.records.insert(serial, record);
        serial
    }

    /// The handle of engine node `node`, given out now if it has none.
    fn found(&mut self, gui: &Gui, node: NodeId) -> u64 {
        if let Some(&serial) = self.by_node.get(&node) {
            return serial;
        }
        let kind = gui.tree().kind(node).map_or(Kind::Other, Kind::of);
        let owner = gui.origin(node).map_or(Owner::Engine, Owner::of);
        self.add(Record::new(node, kind, owner, false))
    }

    /// The record of `serial` while its node lives.
    fn live(&self, gui: &Gui, serial: u64) -> Option<&Record> {
        self.records
            .get(&serial)
            .filter(|record| gui.tree().kind(record.node).is_ok())
    }

    fn of_node(&self, node: NodeId) -> Option<&Record> {
        self.records.get(self.by_node.get(&node)?)
    }

    /// Forgets the handles whose nodes are gone.
    fn prune(&mut self, gui: &Gui) {
        let gone: Vec<u64> = self
            .records
            .iter()
            .filter(|(_, record)| gui.tree().kind(record.node).is_err())
            .map(|(serial, _)| *serial)
            .collect();
        for serial in gone {
            self.forget(serial);
        }
    }

    fn forget(&mut self, serial: u64) -> Option<Record> {
        let record = self.records.remove(&serial)?;
        self.by_node.remove(&record.node);
        Some(record)
    }
}

/// What the layout of the modules' and the map's nodes measures, from the
/// app's fonts and pictures.
pub(crate) trait Measure {
    /// A label's size as drawn: a string-table entry's name (its text) or
    /// literal text.
    fn text(&self, label: &str) -> (i32, i32);
    /// A picture's own size, `None` while it is not loaded.
    fn art(&self, art: &str) -> Option<(i32, i32)>;
    /// What a text part's `Value=` shows now.
    fn value(&self, value: TextValue) -> String;
}

/// The cursor as the last pointer move left it (appendix 7.10, client
/// global 3).
#[derive(Debug, Clone, Copy, Default)]
struct Cursor {
    x: i32,
    y: i32,
    cell: Option<(u16, u16)>,
}

/// How far the pointer moves on either axis from a press on a `Draggable`
/// node before the press is a drag (screen pixels): the usual drag distance
/// (`input::camera`). A shorter one is a click.
const DRAG_DISTANCE: u32 = 4;

/// The left press a `Draggable` node took hold of ([`UiTree::pointer_down`]).
/// The pointer is that node's until the button comes up, wherever it goes.
#[derive(Debug, Clone, Copy)]
struct Drag {
    serial: u64,
    owner: Owner,
    /// Where the press went down (screen pixels).
    from: (i32, i32),
    /// The `Click` value of the press, given on the release when the node
    /// was not dragged.
    row: i32,
    /// Where the modules last heard the pointer is; `None` until the drag
    /// starts ([`DRAG_DISTANCE`]).
    told: Option<(i32, i32)>,
}

/// Client node handles and their sources, over the in-match `Gui`.
pub(crate) struct UiTree {
    /// The node handles given to the modules; [`UiTree::find`] gives an
    /// engine node one the first time a module finds it.
    table: Table,
    /// The nodes each slot origin made.
    made: BTreeMap<super::SlotOrigin, usize>,
    /// Pending client UI events partitioned by destination slot origin so
    /// `Source::Player` and stacked `Mod(k)` layers stay isolated.
    events: BTreeMap<super::SlotOrigin, Vec<ClientEvent>>,
    cursor: Cursor,
    /// Each slot origin's `CaptureMapClick`.
    capture: BTreeMap<super::SlotOrigin, bool>,
    hovered: Option<NodeId>,
    /// The commands the map's buttons gave since the last take.
    commands: Vec<String>,
    /// The topmost button of this tree's under the pointer that a press
    /// would click (shown, enabled, `Clickable`), as the last move left it.
    pointed: Option<NodeId>,
    /// The button of this tree's a left press went down on, until the
    /// release.
    held: Option<NodeId>,
    /// The node a left press holds, until the release.
    drag: Option<Drag>,
    /// Moves whenever [`UiTree::button_look`] or [`UiTree::backdrop`] may
    /// answer otherwise, for the redraw gate ([`UiTree::looks`]).
    looks: u64,
    /// The picture names written on this tree's nodes (`Art`) since the
    /// last take ([`UiTree::take_named_art`]).
    named_art: Vec<String>,
    /// A pointer move came: `cursor` is where the pointer is.
    pointer_seen: bool,
    /// Moves with every write to a decoration or marker, for the redraw
    /// gate and the local looks ([`UiTree::attached_revision`]).
    attached: u64,
    /// The interface's clock (milliseconds) the animations play on
    /// ([`UiTree::set_clock`]).
    now_ms: u64,
    /// A loaded player co-pilot reserves its own share of nodes.
    player: Option<PlayerLabels>,
    /// Active stacked Multi-Mod `ui.wasm` layer indices (`k >= 1`) that receive
    /// `Owner::Engine` and `MAP_CLICK` events.
    active_mod_layers: Vec<u8>,
}

/// How one of the tree's buttons looks now ([`UiTree::button_look`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ButtonLook {
    /// The pointer is over it, and no other button is held.
    pub hovered: bool,
    /// Held down by a left press on it, and the pointer is over it (a
    /// held button the pointer left shows up again, and comes back down
    /// when the pointer returns).
    pub pressed: bool,
}

impl Default for UiTree {
    fn default() -> Self {
        Self::new()
    }
}

impl UiTree {
    pub(crate) fn new() -> Self {
        Self {
            table: Table::default(),
            made: BTreeMap::new(),
            events: BTreeMap::new(),
            cursor: Cursor::default(),
            capture: BTreeMap::new(),
            hovered: None,
            commands: Vec::new(),
            pointed: None,
            held: None,
            drag: None,
            looks: 0,
            named_art: Vec::new(),
            pointer_seen: false,
            attached: 0,
            now_ms: 0,
            player: None,
            active_mod_layers: Vec::new(),
        }
    }

    pub(crate) fn set_player(&mut self, file: Option<&str>) {
        self.player = file.map(PlayerLabels::for_file);
    }

    /// The interface's clock is `now_ms`: what the nodes' animations play
    /// by, and when a write to their playing takes effect.
    pub(crate) fn set_clock(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// The interface's clock as last set.
    pub(crate) fn clock(&self) -> u64 {
        self.now_ms
    }

    /// How node `node` plays its picture file's animation, when a module
    /// holds it.
    pub(crate) fn art_play(&self, node: NodeId) -> Option<ArtPlay> {
        self.table.of_node(node).map(|record| record.art_play)
    }

    /// The frame's `ArtEnded` events (appendix 4.6): each image or button
    /// playing its animation once that showed its last frame for its time
    /// since the last call; `pictures` holds the animations.
    pub(crate) fn end_art(&mut self, gui: &Gui, pictures: &UiPictures) {
        let now = self.now_ms;
        let mut ended = Vec::new();
        for (serial, record) in &mut self.table.records {
            if record.art_ended || record.art_play.looped() || !record.plays_art() {
                continue;
            }
            let Some(timeline) =
                art_name(gui, record.node).and_then(|name| pictures.timeline(name))
            else {
                continue;
            };
            if timeline.ended(record.art_play.position(now), false) {
                record.art_ended = true;
                ended.push((*serial, record.owner));
            }
        }
        for (serial, owner) in ended {
            self.push_node_event(owner, client_event::ART_ENDED, serial, 0);
        }
    }

    /// The frames the shown nodes' animations show on the tree's clock
    /// ([`UiTree::set_clock`]), folded into one number for the redraw gate
    /// (`paint::layers_key`): it moves when one of them steps to its next
    /// frame, and holds while none does. On the tree's clock, not the live
    /// one, so the picture a frame drew is judged by the frames it drew.
    pub(crate) fn art_phase(&self, gui: &Gui, pictures: &UiPictures) -> u64 {
        if !pictures.animates() {
            return 0;
        }
        let now = self.now_ms;
        let mut phase = 0u64;
        for (serial, record) in &self.table.records {
            if !record.plays_art() || !gui.shown(record.node) {
                continue;
            }
            let Some(timeline) = art_name(gui, record.node)
                .and_then(|name| pictures.timeline(name))
                .filter(|timeline| timeline.total() > 0)
            else {
                continue;
            };
            let play = record.art_play;
            let frame = timeline.frame_at(play.position(now), play.looped()) as u64;
            phase = phase
                .wrapping_mul(0x100_0000_01b3)
                .wrapping_add(serial ^ (frame << 40));
        }
        phase
    }

    /// The shown decorations and markers, with their kind: a decoration
    /// when `true`. In handle order.
    pub(crate) fn attached(&self) -> Vec<(bool, Attached)> {
        self.table
            .records
            .values()
            .filter_map(|record| {
                let attached = record.attached.as_deref()?;
                attached
                    .visible
                    .then(|| (record.kind == Kind::Decoration, attached.clone()))
            })
            .collect()
    }

    /// Moves with every change to a decoration or marker.
    pub(crate) fn attached_revision(&self) -> u64 {
        self.attached
    }

    /// The most nodes `source` may hold in `gui`: when no player co-pilot is
    /// loaded, mod and map modules keep their full half of the non-host share;
    /// when a player co-pilot is loaded, it takes a bounded slice (`share / 6`,
    /// at least 1) and mod/map split the rest equally.
    fn cap(&self, gui: &Gui, source: Source) -> usize {
        let share = MOD_MODULE.share(gui.node_limit());
        if self.player.is_none() {
            return match source {
                Source::Mod | Source::Map => share / 2,
                Source::Player => 0,
            };
        }
        let player_cap = (share / 6).max(1).min(share);
        match source {
            Source::Player => player_cap,
            Source::Mod | Source::Map => share.saturating_sub(player_cap) / 2,
        }
    }

    /// Whether `source`'s module may read a node of `owner`. Player co-pilots
    /// may inspect only their own nodes; mod and map modules may inspect any
    /// non-player node.
    fn may_read(source: Source, owner: Owner) -> bool {
        match source {
            Source::Player => owner == Owner::Player,
            Source::Mod | Source::Map => owner != Owner::Player,
        }
    }

    /// Whether `source`'s module may write and remove a node of `owner`
    /// (RFC 10, "Node ownership"). Player co-pilots write only their own
    /// overlay nodes, and mod/map modules cannot modify player co-pilot nodes.
    fn may_write(source: Source, map_ui: MapUi, owner: Owner) -> bool {
        match (source, map_ui) {
            (Source::Mod, _) | (Source::Map, MapUi::Full) => owner != Owner::Player,
            (Source::Map, MapUi::Overlay) => owner == Owner::Map,
            (Source::Map, MapUi::No) => false,
            (Source::Player, _) => owner == Owner::Player,
        }
    }

    /// `client_node_create`.
    #[cfg(test)]
    pub(crate) fn create(
        &mut self,
        gui: &mut Gui,
        source: Source,
        map_ui: MapUi,
        kind: i32,
        parent: i64,
        init: &[NodeInit],
    ) -> Result<(i64, Status), Invalid> {
        self.create_for_origin(
            gui,
            super::SlotOrigin::of_source(source),
            map_ui,
            kind,
            parent,
            init,
        )
    }

    pub(crate) fn create_for_origin(
        &mut self,
        gui: &mut Gui,
        slot_origin: super::SlotOrigin,
        map_ui: MapUi,
        kind: i32,
        parent: i64,
        init: &[NodeInit],
    ) -> Result<(i64, Status), Invalid> {
        let source = slot_origin.abi_source();
        let kind = match Kind::created(kind)? {
            Ok(kind) => kind,
            Err(status) => return Ok((0, status)),
        };
        if source == Source::Map && map_ui == MapUi::No {
            return Ok((0, Status::Refused));
        }
        if self.made.get(&slot_origin).copied().unwrap_or(0) >= self.cap(gui, source) {
            return Ok((0, Status::Refused));
        }
        let origin = slot_origin.gui_origin();
        if kind.attached() && parent != 0 {
            return Ok((0, Status::Refused));
        }
        let made = if parent == 0 {
            let layer = match (source, map_ui) {
                (Source::Map, MapUi::Overlay) | (Source::Player, _) => Layer::Overlay,
                _ => Layer::Panels,
            };
            gui.create_root(layer, origin, kind.gui())
        } else {
            let Some(Target::Node(serial)) = target(parent) else {
                return Err(Invalid(format!("parent {parent:#x} is no node")));
            };
            let Some(holder) = self.table.live(gui, serial) else {
                return Ok((0, Status::Gone));
            };
            if !Self::may_write(source, map_ui, holder.owner) {
                return Ok((0, Status::Refused));
            }
            // Rows and columns hold the other kinds; they do not nest in
            // version 1 (RFC 10, "Static layouts").
            match (holder.kind, kind.group()) {
                (Kind::Row | Kind::Column, true) => return Ok((0, Status::Unsupported)),
                (Kind::Row | Kind::Column, false) => {}
                _ => return Ok((0, Status::Refused)),
            }
            let parent = holder.node;
            gui.create_by(kind.gui(), Some(parent), origin)
        };
        let node = match made {
            Ok(node) => node,
            Err(refused) => return Ok((0, status_of(refused))),
        };
        if kind.attached() {
            // Held, not drawn: the battlefield layer draws it (`field`).
            let _ = gui.set(node, Prop::Visible, Value::Bool(false));
        }
        let serial = self.table.add(Record::new(
            node,
            kind,
            Owner::for_slot_origin(slot_origin),
            !kind.attached(),
        ));
        *self.made.entry(slot_origin).or_insert(0) += 1;
        for value in init {
            if source == Source::Player {
                match node_prop(value.prop) {
                    Ok(Some(NodeProp::Dismissable)) => {
                        self.remove_subtree(gui, node);
                        return Ok((0, Status::Refused));
                    }
                    Ok(_) => {}
                    Err(invalid) => {
                        self.remove_subtree(gui, node);
                        return Err(invalid);
                    }
                }
            }
            if let Err(invalid) = self.write(gui, serial, value.prop, value.value, None) {
                self.remove_subtree(gui, node);
                return Err(invalid);
            }
        }
        Ok((handle(serial), Status::Ok))
    }

    /// `client_node_remove`. An engine node in the match's chrome is hidden
    /// rather than removed (the engine keeps drawing into it); its handle
    /// is gone either way.
    pub(crate) fn remove(
        &mut self,
        gui: &mut Gui,
        source: Source,
        map_ui: MapUi,
        node: i64,
    ) -> Result<Status, Invalid> {
        let Some(Target::Node(serial)) = target(node) else {
            return Err(Invalid(format!("{node:#x} is no node")));
        };
        let table = &mut self.table;
        let Some(record) = table.live(gui, serial) else {
            return Ok(Status::Gone);
        };
        if !Self::may_write(source, map_ui, record.owner) {
            return Ok(Status::Refused);
        }
        let node = record.node;
        if gui.layer(node).is_ok_and(Layer::host_only) {
            let _ = gui.set(node, Prop::Visible, Value::Bool(false));
            table.forget(serial);
            if self.hovered == Some(node) {
                self.hovered = None;
            }
            self.drop_looks(|id| id == node);
            return Ok(Status::Ok);
        }
        self.remove_subtree(gui, node);
        Ok(Status::Ok)
    }

    /// Removes `node` with its subtree, forgetting their handles.
    fn remove_subtree(&mut self, gui: &mut Gui, node: NodeId) {
        let mut gone = Vec::new();
        let _ = gui.tree().walk(node, &mut |id, _| {
            gone.push(id);
            ControlFlow::<()>::Continue(())
        });
        let table = &mut self.table;
        for &id in &gone {
            if let Some(serial) = table.by_node.get(&id).copied() {
                table.forget(serial);
            }
            if let Some(origin) = gui.origin(id).ok().and_then(slot_origin_of)
                && let Some(made) = self.made.get_mut(&origin)
            {
                *made = made.saturating_sub(1);
            }
            if self.hovered == Some(id) {
                self.hovered = None;
            }
        }
        self.drop_looks(|look| gone.contains(&look));
        self.attached += 1;
        let _ = gui.remove(node);
    }

    /// Forgets the pointed and the held button where `gone` says so.
    fn drop_looks(&mut self, gone: impl Fn(NodeId) -> bool) {
        for look in [&mut self.pointed, &mut self.held] {
            if look.is_some_and(&gone) {
                *look = None;
                self.looks += 1;
            }
        }
    }

    /// `client_node_find`: for mod and map modules, this source's nodes first,
    /// then the engine's and the other shared module's (never player co-pilot
    /// nodes); for player co-pilots, only their own nodes. Among one source's
    /// nodes, the first made. A `veraui.ini` or `[VeraUI]` part is named by
    /// its part name, a module's node by the `Name` it gave it ([`name`]).
    /// Record active stacked Multi-Mod `ui.wasm` layer indices (`k >= 1`).
    pub(crate) fn set_active_mod_layers(&mut self, layers: Vec<u8>) {
        self.active_mod_layers = layers;
    }

    #[cfg(test)]
    pub(crate) fn find(&mut self, gui: &Gui, source: Source, name: &str) -> (i64, Status) {
        self.find_for_origin(gui, super::SlotOrigin::of_source(source), name)
    }

    pub(crate) fn find_for_origin(
        &mut self,
        gui: &Gui,
        slot_origin: super::SlotOrigin,
        name: &str,
    ) -> (i64, Status) {
        let storage: [Owner; 3];
        let order: &[Owner] = match slot_origin {
            super::SlotOrigin::Player => &[Owner::Player],
            super::SlotOrigin::Mod(0) => &[Owner::Mod, Owner::Engine, Owner::Map],
            super::SlotOrigin::Mod(k) => {
                storage = [Owner::ModLayer(k), Owner::Engine, Owner::Map];
                &storage
            }
            super::SlotOrigin::Map => &[Owner::Map, Owner::Engine, Owner::Mod],
        };
        let table = &mut self.table;
        for &owner in order {
            let found = match owner {
                Owner::Engine => [Origin::Host, Origin::Layout, Origin::Player]
                    .into_iter()
                    .find_map(|origin| gui.find_by(origin, name)),
                Owner::Mod | Owner::ModLayer(_) | Owner::Map | Owner::Player => table
                    .records
                    .values()
                    .filter(|record| record.owner == owner)
                    .find(|record| {
                        matches!(
                            gui.get(record.node, Prop::Name),
                            Ok(Some(Value::Text(named))) if named.eq_ignore_ascii_case(name)
                        )
                    })
                    .map(|record| record.node),
            };
            if let Some(node) = found {
                return (handle(table.found(gui, node)), Status::Ok);
            }
        }
        (0, Status::NotFound)
    }

    /// `client_get` on a node (kind 5) or the cursor (kind 6, 3). A string
    /// property (`Name`, `Label`, `Art`, `Items`, `ItemTooltips`) has no
    /// number to read: `Unsupported`.
    #[cfg(test)]
    pub(crate) fn get(
        &self,
        gui: &Gui,
        source: Source,
        reference: i64,
        prop: i32,
    ) -> Result<(i64, Status), Invalid> {
        self.get_with(gui, source, reference, prop, None)
    }

    /// [`Self::get`] with the picture files `pictures` the nodes' `ArtFrame`
    /// and `ArtFrames` read (none: a node shows its first of none).
    #[cfg(test)]
    pub(crate) fn get_with(
        &self,
        gui: &Gui,
        source: Source,
        reference: i64,
        prop: i32,
        pictures: Option<&UiPictures>,
    ) -> Result<(i64, Status), Invalid> {
        self.get_with_origin(
            gui,
            super::SlotOrigin::of_source(source),
            reference,
            prop,
            pictures,
        )
    }

    pub(crate) fn get_with_origin(
        &self,
        gui: &Gui,
        slot_origin: super::SlotOrigin,
        reference: i64,
        prop: i32,
        pictures: Option<&UiPictures>,
    ) -> Result<(i64, Status), Invalid> {
        let source = slot_origin.abi_source();
        let serial = match target(reference) {
            Some(Target::Node(serial)) => serial,
            Some(Target::Cursor) => {
                let value = match cursor_prop(prop)? {
                    Some(CursorProp::X) => i64::from(self.cursor.x),
                    Some(CursorProp::Y) => i64::from(self.cursor.y),
                    Some(CursorProp::Cell) => self.cursor.cell.map_or(0, cell_ref),
                    Some(CursorProp::CaptureMapClick) => {
                        i64::from(self.capture.get(&slot_origin).copied().unwrap_or(false))
                    }
                    None => return Ok((0, Status::Unsupported)),
                };
                return Ok((value, Status::Ok));
            }
            Some(Target::OtherGlobal) => return Ok((0, Status::Unsupported)),
            None => return Err(Invalid(format!("{reference:#x} is no client reference"))),
        };
        prop_name(prop)?;
        let Some(record) = self.table.live(gui, serial) else {
            return Ok((0, Status::Gone));
        };
        if !Self::may_read(source, record.owner) {
            return Ok((0, Status::Refused));
        }
        let Some(prop) = node_prop(prop)? else {
            return Ok((0, Status::Unsupported));
        };
        if let Some(attached) = record.attached.as_deref() {
            return Ok(attached_get(attached, prop));
        }
        let node = record.node;
        let rect = gui.tree().screen_hit_rect(node).unwrap_or_default();
        let bool_prop = |prop: Prop| match gui.get(node, prop) {
            Ok(Some(Value::Bool(on))) => i64::from(*on),
            _ => 1,
        };
        let value = match prop {
            NodeProp::X if record.placed => i64::from(record.place.x),
            NodeProp::Y if record.placed => i64::from(record.place.y),
            NodeProp::X => i64::from(rect.x),
            NodeProp::Y => i64::from(rect.y),
            NodeProp::Width => i64::from(
                record
                    .place
                    .width
                    .filter(|_| record.placed)
                    .unwrap_or(rect.w),
            ),
            NodeProp::Height => i64::from(
                record
                    .place
                    .height
                    .filter(|_| record.placed)
                    .unwrap_or(rect.h),
            ),
            NodeProp::Hold => i64::from(record.place.hold),
            NodeProp::Gap if record.kind.group() => i64::from(record.gap),
            NodeProp::Visible => bool_prop(Prop::Visible),
            NodeProp::Enabled if matches!(record.kind, Kind::Button | Kind::List) => {
                bool_prop(Prop::Enabled)
            }
            NodeProp::Dismissable => record.dismissable as i64,
            NodeProp::Clickable => i64::from(record.clickable),
            NodeProp::Hoverable => i64::from(record.hoverable),
            NodeProp::Draggable if record.placed => i64::from(record.draggable),
            NodeProp::Backdrop if record.kind == Kind::Text => i64::from(record.backdrop),
            NodeProp::Fill if record.kind == Kind::Bar => match gui.get(node, Prop::Fill) {
                Ok(Some(Value::Int(fill))) => i64::from(*fill),
                _ => 0,
            },
            NodeProp::ArtSpeed if record.plays_art() => i64::from(record.art_play.speed()),
            NodeProp::ArtLoop if record.plays_art() => i64::from(record.art_play.looped()),
            NodeProp::ArtFit if record.placed && record.plays_art() => record.art_fit as i64,
            NodeProp::Tint if record.inked() => record.tint.map_or(-1, i64::from),
            NodeProp::ArtFrames if record.plays_art() => art_name(gui, node)
                .zip(pictures)
                .map_or(0, |(name, pictures)| pictures.frame_count(name) as i64),
            NodeProp::ArtFrame if record.plays_art() => art_name(gui, node)
                .zip(pictures)
                .and_then(|(name, pictures)| pictures.timeline(name))
                .map_or(0, |timeline| {
                    let play = record.art_play;
                    timeline.frame_at(play.position(self.now_ms), play.looped()) as i64
                }),
            _ => return Ok((0, Status::Unsupported)),
        };
        Ok((value, Status::Ok))
    }

    /// `client_set` on a node or the cursor.
    #[cfg(test)]
    pub(crate) fn set(
        &mut self,
        gui: &mut Gui,
        source: Source,
        map_ui: MapUi,
        reference: i64,
        prop: i32,
        value: i64,
    ) -> Result<Status, Invalid> {
        self.set_with(gui, source, map_ui, reference, prop, value, None)
    }

    /// [`Self::set`] with the picture files `pictures` a node's `ArtFrame`
    /// and `ArtLoop` play.
    #[allow(
        clippy::too_many_arguments,
        reason = "set's, and the pictures it reads"
    )]
    #[cfg(test)]
    pub(crate) fn set_with(
        &mut self,
        gui: &mut Gui,
        source: Source,
        map_ui: MapUi,
        reference: i64,
        prop: i32,
        value: i64,
        pictures: Option<&UiPictures>,
    ) -> Result<Status, Invalid> {
        self.set_with_origin(
            gui,
            super::SlotOrigin::of_source(source),
            map_ui,
            reference,
            prop,
            value,
            pictures,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "set's, and the pictures it reads"
    )]
    pub(crate) fn set_with_origin(
        &mut self,
        gui: &mut Gui,
        slot_origin: super::SlotOrigin,
        map_ui: MapUi,
        reference: i64,
        prop: i32,
        value: i64,
        pictures: Option<&UiPictures>,
    ) -> Result<Status, Invalid> {
        let source = slot_origin.abi_source();
        let serial = match target(reference) {
            Some(Target::Node(serial)) => serial,
            Some(Target::Cursor) => {
                return Ok(match cursor_prop(prop)? {
                    Some(CursorProp::CaptureMapClick) if source == Source::Player => {
                        Status::Refused
                    }
                    Some(CursorProp::CaptureMapClick) => {
                        self.capture.insert(slot_origin, value != 0);
                        Status::Ok
                    }
                    // Read only.
                    Some(_) => Status::Refused,
                    None => Status::Unsupported,
                });
            }
            Some(Target::OtherGlobal) => return Ok(Status::Unsupported),
            None => return Err(Invalid(format!("{reference:#x} is no client reference"))),
        };
        let Some(record) = self.table.live(gui, serial) else {
            prop_name(prop)?;
            return Ok(Status::Gone);
        };
        if !Self::may_write(source, map_ui, record.owner) {
            prop_name(prop)?;
            return Ok(Status::Refused);
        }
        self.write(gui, serial, prop, value, pictures)
    }

    /// Writes number property `prop` of the node `serial`, whose writer
    /// was checked; `pictures` holds the animations it may play.
    fn write(
        &mut self,
        gui: &mut Gui,
        serial: u64,
        prop: i32,
        value: i64,
        pictures: Option<&UiPictures>,
    ) -> Result<Status, Invalid> {
        let Some(prop) = node_prop(prop)? else {
            return Ok(Status::Unsupported);
        };
        let now = self.now_ms;
        let Some(record) = self.table.records.get_mut(&serial) else {
            return Ok(Status::Gone);
        };
        if let Some(attached) = record.attached.as_deref_mut() {
            let kind = record.kind;
            let status = attached_write(attached, kind, prop, value)?;
            if status == Status::Ok {
                self.attached += 1;
            }
            return Ok(status);
        }
        let node = record.node;
        let place = |value: i64| value.clamp(-FAR, FAR) as i32;
        let size = |value: i64| (value > 0).then(|| value.min(FAR) as i32);
        let gui_set = |gui: &mut Gui, prop: Prop, to: Value| match gui.set(node, prop, to) {
            Ok(()) => Status::Ok,
            Err(refused) => status_of(refused),
        };
        Ok(match prop {
            // Strings are written with `client_set_bytes`.
            NodeProp::Name
            | NodeProp::Label
            | NodeProp::Art
            | NodeProp::Items
            | NodeProp::ItemTooltips => Status::Unsupported,
            NodeProp::X | NodeProp::Y | NodeProp::Width | NodeProp::Height | NodeProp::Hold
                if !record.placed =>
            {
                // The engine places its own nodes.
                Status::Unsupported
            }
            NodeProp::X => {
                record.place.x = place(value);
                Status::Ok
            }
            NodeProp::Y => {
                record.place.y = place(value);
                Status::Ok
            }
            NodeProp::Width => {
                record.place.width = size(value);
                Status::Ok
            }
            NodeProp::Height => {
                record.place.height = size(value);
                Status::Ok
            }
            NodeProp::Hold => {
                let Some(hold) = u8::try_from(value)
                    .ok()
                    .filter(|hold| usize::from(*hold) < HOLDS.len())
                else {
                    return Err(Invalid(format!("Hold {value}")));
                };
                record.place.hold = hold;
                Status::Ok
            }
            NodeProp::Gap if record.kind.group() => {
                record.gap = value.clamp(0, FAR) as i32;
                Status::Ok
            }
            NodeProp::Visible => gui_set(gui, Prop::Visible, Value::Bool(value != 0)),
            NodeProp::Enabled if matches!(record.kind, Kind::Button | Kind::List) => {
                gui_set(gui, Prop::Enabled, Value::Bool(value != 0))
            }
            NodeProp::Dismissable => {
                if record.owner == Owner::Player {
                    return Ok(Status::Refused);
                }
                record.dismissable = match value {
                    0 => Dismissal::Never,
                    2 => Dismissal::Escape,
                    _ => Dismissal::PressOrEscape,
                };
                Status::Ok
            }
            NodeProp::Clickable => {
                record.clickable = value != 0;
                Status::Ok
            }
            NodeProp::Hoverable => {
                record.hoverable = value != 0;
                Status::Ok
            }
            // The engine's own nodes stay where it places them.
            NodeProp::Draggable if record.placed => {
                record.draggable = value != 0;
                Status::Ok
            }
            NodeProp::Backdrop if record.kind == Kind::Text => {
                if record.backdrop != (value != 0) {
                    record.backdrop = value != 0;
                    // Not the GUI's: the redraw gate learns of it here.
                    self.looks += 1;
                }
                Status::Ok
            }
            NodeProp::Fill if record.kind == Kind::Bar => {
                gui_set(gui, Prop::Fill, Value::Int(value.clamp(0, 100) as i32))
            }
            NodeProp::ArtSpeed if record.plays_art() => {
                record.art_play.set_speed(value, now);
                Status::Ok
            }
            // After an `ArtEnded`, from the first frame again.
            NodeProp::ArtLoop if record.plays_art() => {
                let timeline = art_name(gui, node)
                    .zip(pictures)
                    .and_then(|(name, pictures)| pictures.timeline(name));
                if record.art_ended {
                    record.art_play.seek(0, now);
                }
                record.art_play.set_looped(value != 0, timeline, now);
                record.art_ended = false;
                Status::Ok
            }
            // A frame the picture has (a still picture: 0); playing on
            // from its start.
            NodeProp::ArtFrame if record.plays_art() => {
                let found = art_name(gui, node).zip(pictures).map(|(name, pictures)| {
                    (pictures.frame_count(name), pictures.timeline(name).cloned())
                });
                let frames = found.as_ref().map_or(1, |(frames, _)| (*frames).max(1));
                match usize::try_from(value).ok().filter(|frame| *frame < frames) {
                    Some(frame) => {
                        let start = found
                            .and_then(|(_, timeline)| timeline)
                            .map_or(0, |timeline| timeline.start(frame));
                        record.art_play.seek(start, now);
                        record.art_ended = false;
                        Status::Ok
                    }
                    None => Status::Refused,
                }
            }
            NodeProp::ArtFrames if record.plays_art() => Status::Refused,
            NodeProp::ArtFit if record.placed && record.plays_art() => {
                let fit = match value {
                    0 => ArtFit::Own,
                    1 => ArtFit::Stretch,
                    2 => ArtFit::Cut,
                    _ => return Ok(Status::Refused),
                };
                if record.art_fit != fit {
                    record.art_fit = fit;
                    // Not the GUI's: the redraw gate learns of it here.
                    self.looks += 1;
                }
                Status::Ok
            }
            NodeProp::Tint if record.inked() => {
                let Ok(tint) = tint(value) else {
                    return Ok(Status::Refused);
                };
                if record.tint != tint {
                    record.tint = tint;
                    self.looks += 1;
                }
                Status::Ok
            }
            _ => Status::Unsupported,
        })
    }

    /// `client_set_bytes` on a node: `Name` (see [`name`]), `Label`, `Art`,
    /// `Items` (one entry a line), `ItemTooltips`.
    #[cfg(test)]
    pub(crate) fn set_bytes(
        &mut self,
        gui: &mut Gui,
        source: Source,
        map_ui: MapUi,
        reference: i64,
        prop: i32,
        bytes: &[u8],
    ) -> Result<Status, Invalid> {
        self.set_bytes_for_origin(
            gui,
            super::SlotOrigin::of_source(source),
            map_ui,
            reference,
            prop,
            bytes,
        )
    }

    pub(crate) fn set_bytes_for_origin(
        &mut self,
        gui: &mut Gui,
        slot_origin: super::SlotOrigin,
        map_ui: MapUi,
        reference: i64,
        prop: i32,
        bytes: &[u8],
    ) -> Result<Status, Invalid> {
        let source = slot_origin.abi_source();
        let serial = match target(reference) {
            Some(Target::Node(serial)) => serial,
            Some(Target::Cursor | Target::OtherGlobal) => {
                prop_name(prop)?;
                return Ok(Status::Unsupported);
            }
            None => return Err(Invalid(format!("{reference:#x} is no client reference"))),
        };
        let prop = node_prop(prop)?;
        let text = std::str::from_utf8(bytes)
            .map_err(|_| Invalid("a string that is no UTF-8".to_owned()))?;
        let table = &mut self.table;
        let Some(record) = table.live(gui, serial) else {
            return Ok(Status::Gone);
        };
        if !Self::may_write(source, map_ui, record.owner) {
            return Ok(Status::Refused);
        }
        if prop == Some(NodeProp::Name) {
            return Ok(name_for_origin(gui, table, slot_origin, serial, text));
        }
        let Some(record) = table.records.get_mut(&serial) else {
            return Ok(Status::Gone);
        };
        if let Some(attached) = record.attached.as_deref_mut() {
            let status = match (prop, record.kind) {
                (Some(NodeProp::Label), _) => {
                    attached.label = text.to_owned();
                    Status::Ok
                }
                (Some(NodeProp::Art), _) => {
                    attached.art = text.to_owned();
                    if !text.is_empty() {
                        self.named_art.push(text.to_owned());
                    }
                    Status::Ok
                }
                (Some(NodeProp::Anim), Kind::Decoration) => {
                    attached.anim = text.to_owned();
                    Status::Ok
                }
                (Some(NodeProp::Items), Kind::MapMarker) => match marker_cells(text) {
                    Some(cells) => {
                        attached.cells = cells;
                        Status::Ok
                    }
                    None => Status::Refused,
                },
                _ => Status::Unsupported,
            };
            if status == Status::Ok {
                self.attached += 1;
            }
            return Ok(status);
        }
        let (node, placed) = (record.node, record.placed);
        let (gui_prop, value) = match (prop, record.kind) {
            (Some(NodeProp::Label), Kind::Text | Kind::Button) => {
                // The label replaces a text's value from now on.
                if record.value.take().is_some() {
                    let _ = gui.clear(node, Prop::Text);
                }
                let label = if slot_origin.is_player() && record.kind == Kind::Button {
                    self.player.map_or(text, |player| player.button(text))
                } else {
                    text
                };
                (Prop::Label, Value::Text(label.to_owned()))
            }
            (Some(NodeProp::Art), Kind::Button | Kind::Image) => {
                (Prop::Art, Value::Text(text.to_owned()))
            }
            (Some(NodeProp::Items), Kind::List) => {
                let items = if text.is_empty() {
                    Vec::new()
                } else {
                    text.split('\n')
                        .map(|line| line.trim_end_matches('\r').to_owned())
                        .collect()
                };
                (Prop::Items, Value::Items(items))
            }
            // A native grid's items are its own.
            (Some(NodeProp::Items), Kind::Group) => return Ok(Status::Refused),
            (Some(NodeProp::ItemTooltips), Kind::Group) => {
                record.item_tooltips = text.to_owned();
                return Ok(Status::Ok);
            }
            _ => return Ok(Status::Unsupported),
        };
        Ok(match gui.set(node, gui_prop, value) {
            Ok(()) => {
                // A picture this tree's layers draw is found by its name
                // (`paint`); the chrome's parts draw the layout's.
                if placed && gui_prop == Prop::Art && !text.is_empty() {
                    self.named_art.push(text.to_owned());
                }
                // A new picture plays from its first frame.
                if gui_prop == Prop::Art
                    && let Some(record) = self.table.records.get_mut(&serial)
                {
                    record.art_play.seek(0, self.now_ms);
                    record.art_ended = false;
                }
                Status::Ok
            }
            Err(refused) => status_of(refused),
        })
    }

    /// Takes away every node a source's module made (module disabled or
    /// unloaded). The map's `[VeraUI]` parts stay: they are its layout's.
    /// Whether `event` is a player input the module of `source` answers
    /// (RFC 0001 0.3.0, `client_send_order`'s input orders): a `Click` on
    /// one of its nodes (for the mod also the engine's and its
    /// `veraui.ini` parts), or a `MapClick` while it captures map clicks.
    /// Player co-pilots (`Source::Player`) never receive input-order exemptions.
    #[cfg(test)]
    pub(crate) fn module_input(&self, source: Source, event: &ClientEvent) -> bool {
        self.module_input_for_origin(super::SlotOrigin::of_source(source), event)
    }

    pub(crate) fn module_input_for_origin(
        &self,
        origin: super::SlotOrigin,
        event: &ClientEvent,
    ) -> bool {
        if origin.is_player() {
            return false;
        }
        match event.kind {
            client_event::CLICK => {
                let serial = (event.reference & PAYLOAD) as u64;
                self.table
                    .records
                    .get(&serial)
                    .is_some_and(|record| match origin {
                        super::SlotOrigin::Mod(0) => {
                            matches!(record.owner, Owner::Mod | Owner::Engine)
                        }
                        super::SlotOrigin::Mod(k) => record.owner == Owner::ModLayer(k),
                        super::SlotOrigin::Map => record.owner == Owner::Map,
                        super::SlotOrigin::Player => false,
                    })
            }
            client_event::MAP_CLICK => self.capture.get(&origin).copied().unwrap_or(false),
            _ => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn remove_source(&mut self, gui: &mut Gui, source: Source) {
        self.remove_origin_slot(gui, super::SlotOrigin::of_source(source));
    }

    pub(crate) fn remove_origin_slot(&mut self, gui: &mut Gui, origin: super::SlotOrigin) {
        self.attached += 1;
        gui.remove_origin(origin.gui_origin());
        self.table.prune(gui);
        self.drop_lost_drag(gui);
        self.made.remove(&origin);
        self.capture.remove(&origin);
        self.events.remove(&origin);
        if origin.is_player() {
            self.player = None;
        }
        if let super::SlotOrigin::Mod(k) = origin
            && k > 0
        {
            self.active_mod_layers.retain(|&layer| layer != k);
        }
        if self
            .hovered
            .is_some_and(|node| gui.tree().kind(node).is_err())
        {
            self.hovered = None;
        }
        self.drop_looks(|node| gui.tree().kind(node).is_err());
    }

    /// The picture names written on the nodes this tree places (a module's
    /// `Art`, a map part's `Art=`) since the last take: what the frame
    /// finds before it draws (`paint::build`). Empty on most frames.
    pub(crate) fn take_named_art(&mut self) -> Vec<String> {
        std::mem::take(&mut self.named_art)
    }

    /// Picture names taken that could not be looked for yet, to be taken
    /// again by the next [`UiTree::take_named_art`].
    pub(crate) fn requeue_art(&mut self, names: Vec<String>) {
        self.named_art.extend(names);
    }

    /// The pictures the decorations and markers show over the battlefield.
    pub(crate) fn attached_art(&self) -> impl Iterator<Item = &str> {
        self.table
            .records
            .values()
            .filter_map(|record| record.attached.as_deref())
            .map(|attached| attached.art.as_str())
            .filter(|art| !art.is_empty())
    }

    /// How button `node` looks now: hovered, pressed (see [`ButtonLook`]).
    /// Only the buttons this tree places have looks; the chrome's draw
    /// their own.
    pub(crate) fn button_look(&self, node: NodeId) -> ButtonLook {
        let pointed = self.pointed == Some(node);
        ButtonLook {
            // A held button looks pressed, not hovered; while one is
            // held no other hovers.
            hovered: pointed && self.held.is_none(),
            pressed: pointed && self.held == Some(node),
        }
    }

    /// Whether text `node` stands on black over the battlefield (appendix
    /// 7.10 `Backdrop`); a node this tree does not know does.
    pub(crate) fn backdrop(&self, node: NodeId) -> bool {
        let table = &self.table;
        table
            .by_node
            .get(&node)
            .and_then(|serial| table.records.get(serial))
            .is_none_or(|record| record.backdrop)
    }

    /// How node `node`'s picture sits on it (appendix 7.10 `ArtFit`).
    pub(crate) fn art_fit(&self, node: NodeId) -> ArtFit {
        self.table
            .of_node(node)
            .map_or(ArtFit::Own, |record| record.art_fit)
    }

    /// The colour node `node` draws in instead of the side's (appendix 7.10
    /// `Tint`), `0xRRGGBB`.
    pub(crate) fn tint(&self, node: NodeId) -> Option<u32> {
        self.table.of_node(node)?.tint
    }

    /// What the buttons' looks are judged by in a redraw
    /// (`paint::layers_key`): it moves with every change of
    /// [`UiTree::button_look`]'s, [`UiTree::backdrop`]'s,
    /// [`UiTree::art_fit`]'s and [`UiTree::tint`]'s answers.
    pub(crate) fn looks(&self) -> u64 {
        self.looks
    }

    /// The topmost button this tree places at `x`, `y` that a press would
    /// click.
    fn button_at(&self, gui: &Gui, x: i32, y: i32) -> Option<NodeId> {
        let table = &self.table;
        pressed_at(table, gui, x, y).filter(|&id| {
            table
                .of_node(id)
                .is_some_and(|record| record.placed && record.kind == Kind::Button)
        })
    }

    /// The frame's `Click`, `Hover`, `Dismiss`, `ArtEnded`, and `MapClick`
    /// events, partitioned per destination source.
    #[cfg(test)]
    pub(crate) fn take_events(&mut self) -> [Vec<ClientEvent>; Source::COUNT] {
        let mut by_origin = self.take_events_by_origin();
        [
            by_origin.remove(&super::SlotOrigin::Mod(0)).unwrap_or_default(),
            by_origin.remove(&super::SlotOrigin::Map).unwrap_or_default(),
            by_origin.remove(&super::SlotOrigin::Player).unwrap_or_default(),
        ]
    }

    pub(crate) fn take_events_by_origin(&mut self) -> BTreeMap<super::SlotOrigin, Vec<ClientEvent>> {
        std::mem::take(&mut self.events)
    }

    /// Drops queued tree events when no client Wasm slots are loaded.
    pub(crate) fn clear_events(&mut self) {
        self.events.clear();
    }

    /// The `Command=`s of the map's buttons clicked since the last take, for
    /// the app to give as a layout button's (`presentation::layout_parts`).
    pub(crate) fn take_commands(&mut self) -> Vec<String> {
        std::mem::take(&mut self.commands)
    }

    /// What a module's `ItemTooltips` on cameo grid `grid` adds to the
    /// tooltip of type `type_name` (appendix 7.10): the text after the `=`
    /// of the first line naming it, types matched as INI names are (ASCII
    /// case aside). `None` while no module wrote the grid's or no line
    /// names the type.
    pub(crate) fn item_tooltip(&self, grid: NodeId, type_name: &str) -> Option<String> {
        self.table
            .of_node(grid)?
            .item_tooltips
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case(type_name))
            .map(|(_, extra)| extra.trim().to_owned())
            .filter(|extra| !extra.is_empty())
    }

    fn push_for(&mut self, source: Source, kind: i32, reference: i64, value: i32) {
        self.push_for_origin(super::SlotOrigin::of_source(source), kind, reference, value);
    }

    fn push_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        kind: i32,
        reference: i64,
        value: i32,
    ) {
        self.events
            .entry(origin)
            .or_default()
            .push(event(kind, reference, -1, value));
    }

    /// Routes node-scoped UI events (`Click`, `Hover`, `Dismiss`, `ArtEnded`,
    /// the drags') to the [`listeners`] of the node's `owner`.
    fn push_node_event(&mut self, owner: Owner, kind: i32, serial: u64, value: i32) {
        match owner {
            Owner::ModLayer(k) => {
                self.push_for_origin(super::SlotOrigin::Mod(k), kind, handle(serial), value);
            }
            Owner::Engine => {
                for &source in listeners(Owner::Engine) {
                    self.push_for(source, kind, handle(serial), value);
                }
                let layers = self.active_mod_layers.clone();
                for k in layers {
                    self.push_for_origin(super::SlotOrigin::Mod(k), kind, handle(serial), value);
                }
            }
            other => {
                for &source in listeners(other) {
                    self.push_for(source, kind, handle(serial), value);
                }
            }
        }
    }

    /// `DragStarted` or `DragMoved` (`kind`) at `x`, `y`. A move right after
    /// a move of the same node takes its place: the modules hear where the
    /// pointer is now, not every step it took, so a fast mouse does not
    /// fill the frame's events.
    fn push_drag(&mut self, drag: Drag, kind: i32, (x, y): (i32, i32)) {
        let told = event(kind, handle(drag.serial), x, y);
        let push_one = |events: &mut BTreeMap<super::SlotOrigin, Vec<ClientEvent>>,
                        origin: super::SlotOrigin| {
            let queue = events.entry(origin).or_default();
            match queue.last_mut() {
                Some(last)
                    if kind == client_event::DRAG_MOVED
                        && last.kind == kind
                        && last.reference == told.reference =>
                {
                    *last = told.clone();
                }
                _ => queue.push(told.clone()),
            }
        };
        match drag.owner {
            Owner::ModLayer(k) => push_one(&mut self.events, super::SlotOrigin::Mod(k)),
            Owner::Engine => {
                for &source in listeners(Owner::Engine) {
                    push_one(&mut self.events, super::SlotOrigin::of_source(source));
                }
                for &k in &self.active_mod_layers {
                    push_one(&mut self.events, super::SlotOrigin::Mod(k));
                }
            }
            other => {
                for &source in listeners(other) {
                    push_one(&mut self.events, super::SlotOrigin::of_source(source));
                }
            }
        }
    }

    /// The pointer is at `x`, `y` while a node holds it: the drag starts
    /// [`DRAG_DISTANCE`] from the press, and each new place is told once. A
    /// button dragged comes up again.
    fn drag_to(&mut self, x: i32, y: i32) {
        let Some(mut drag) = self.drag else {
            return;
        };
        if drag.told.is_none() {
            let (from_x, from_y) = drag.from;
            if x.abs_diff(from_x).max(y.abs_diff(from_y)) < DRAG_DISTANCE {
                return;
            }
            self.push_drag(drag, client_event::DRAG_STARTED, drag.from);
            if self.held.take().is_some() | self.pointed.take().is_some() {
                self.looks += 1;
            }
        }
        if drag.told != Some((x, y)) {
            self.push_drag(drag, client_event::DRAG_MOVED, (x, y));
            drag.told = Some((x, y));
        }
        self.drag = Some(drag);
    }

    /// The node that held the pointer has it no longer: `DragEnded`, its
    /// value 1 when the button came up (`released`), 0 when the pointer was
    /// taken away. A press that never became a drag gives none.
    fn end_drag(&mut self, released: bool) {
        if let Some(drag) = self.drag.take()
            && drag.told.is_some()
        {
            self.push_node_event(
                drag.owner,
                client_event::DRAG_ENDED,
                drag.serial,
                i32::from(released),
            );
        }
    }

    /// Ends a drag whose node went, was hidden or is `Draggable` no more.
    fn drop_lost_drag(&mut self, gui: &Gui) {
        if self.drag.is_some_and(|drag| {
            !self
                .table
                .live(gui, drag.serial)
                .is_some_and(|record| record.draggable && gui.shown(record.node))
        }) {
            self.end_drag(false);
        }
    }

    /// The game took the pointer away (the window lost it, a menu opened):
    /// what a press held is let go, as if it was never pressed.
    pub(crate) fn cancel_pointer(&mut self) {
        if self.held.take().is_some() {
            self.looks += 1;
        }
        self.end_drag(false);
    }

    /// Whether a node holds the pointer ([`Drag`]): the game neither scrolls
    /// at the screen's edge nor hovers anything meanwhile.
    pub(crate) fn holds_pointer(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether a press where the pointer is would go to a node this tree
    /// places, not to the game.
    pub(crate) fn over_node(&self, gui: &Gui) -> bool {
        let Cursor { x, y, .. } = self.cursor;
        self.holds_pointer()
            || self.pointer_seen
                && pressed_at(&self.table, gui, x, y)
                    .and_then(|node| self.table.of_node(node))
                    .is_some_and(|record| record.placed)
    }

    /// The pointer moved to `x`, `y` (screen pixels), over map cell `cell`
    /// (none off the map): the cursor's `X`, `Y` and `Cell`, `Hover` as it
    /// enters and leaves `Hoverable` nodes, and the button it is over
    /// ([`UiTree::button_look`]). While a node holds the pointer
    /// ([`Drag`]), that node's drag alone.
    pub(crate) fn pointer_move(&mut self, gui: &Gui, x: i32, y: i32, cell: Option<(u16, u16)>) {
        self.cursor = Cursor { x, y, cell };
        self.pointer_seen = true;
        if self.holds_pointer() {
            self.drag_to(x, y);
            return;
        }
        self.point_at(gui, x, y);
        self.hover_at(gui, x, y);
    }

    /// `Hover` for the `Hoverable` node the pointer left and the one it is
    /// over at `x`, `y` now.
    fn hover_at(&mut self, gui: &Gui, x: i32, y: i32) {
        let table = &self.table;
        let over = gui.top_at(&POINTER_LAYERS, x, y, |id| {
            table.of_node(id).is_some_and(|record| record.hoverable)
        });
        if over == self.hovered {
            return;
        }
        let left = self
            .hovered
            .and_then(|node| table.by_node.get(&node).copied())
            .and_then(|serial| table.records.get(&serial).map(|record| (serial, record.owner)));
        let entered = over
            .and_then(|node| table.by_node.get(&node).copied())
            .and_then(|serial| table.records.get(&serial).map(|record| (serial, record.owner)));
        self.hovered = over;
        if let Some((serial, owner)) = left {
            self.push_node_event(owner, client_event::HOVER, serial, 0);
        }
        if let Some((serial, owner)) = entered {
            self.push_node_event(owner, client_event::HOVER, serial, 1);
        }
    }

    /// A mouse press (`button` 0 left, 1 right) at `x`, `y`; `cell` is the
    /// map cell under it when the press would reach the map (none over the
    /// sidebar, a chrome control or off the map). In order:
    ///
    /// - `Dismiss` for each shown node the press is outside whose
    ///   `Dismissable` is 1.
    /// - The topmost `Clickable` or `Draggable` node under it (an enabled
    ///   one, for a button or a list) takes it; a right press only stops
    ///   there. A `Draggable` one holds the pointer until the release
    ///   ([`Drag`]), and what the press was shows then. Another gets its
    ///   `Click`, the value the list row or −1. A map button's command is
    ///   given with its click.
    /// - Otherwise `MapClick` with the cell.
    ///
    /// True: consumed, the game must not see it (a `Dismiss` press, a press
    /// on a module's or the map's node, any while a node holds the pointer,
    /// or a map click under `CaptureMapClick`). A click on an engine node
    /// found by a module is not consumed: the chrome acts on it as before.
    pub(crate) fn pointer_down(
        &mut self,
        gui: &mut Gui,
        x: i32,
        y: i32,
        button: u8,
        cell: Option<(u16, u16)>,
    ) -> bool {
        if self.holds_pointer() {
            if button != 0 {
                return true;
            }
            // Its release never came.
            self.end_drag(false);
        }
        let (mut consumed, mut handled) = (false, false);
        self.point_at(gui, x, y);
        if button == 0 && self.pointed.is_some() && self.held != self.pointed {
            self.held = self.pointed;
            self.looks += 1;
        }
        let table = &self.table;
        let dismissed: Vec<(u64, Owner)> = table
            .records
            .iter()
            .filter(|(_, record)| {
                record.dismissable == Dismissal::PressOrEscape
                    && gui.tree().kind(record.node).is_ok()
                    && gui.shown(record.node)
                    && !gui
                        .tree()
                        .screen_hit_rect(record.node)
                        .is_ok_and(|rect| rect.contains(x, y))
            })
            .map(|(serial, record)| (*serial, record.owner))
            .collect();
        let pressed = pressed_at(table, gui, x, y);
        let pressed = pressed.and_then(|node| {
            let serial = *table.by_node.get(&node)?;
            let record = table.records.get(&serial)?;
            let row = match record.kind {
                Kind::List => list_row(gui, node, y, record.row_height).map_or(-1, |row| row as i32),
                _ => -1,
            };
            Some((node, serial, record.owner, record.draggable, row))
        });
        for (serial, owner) in dismissed {
            self.push_node_event(owner, client_event::DISMISS, serial, -1);
            consumed = true;
            handled = true;
        }
        if let Some((node, serial, owner, draggable, row)) = pressed {
            handled = true;
            consumed |= !gui.layer(node).is_ok_and(Layer::host_only);
            match button {
                0 if draggable => {
                    self.drag = Some(Drag {
                        serial,
                        owner,
                        from: (x, y),
                        row,
                        told: None,
                    });
                }
                0 => self.click(serial, row),
                _ => {}
            }
        }
        if !handled && let Some(cell) = cell {
            let reference = cell_ref(cell);
            let button = i32::from(button);
            let captured = self.capture.values().copied().any(|on| on);
            self.push_for(Source::Mod, client_event::MAP_CLICK, reference, button);
            let layers = self.active_mod_layers.clone();
            for k in layers {
                self.push_for_origin(
                    super::SlotOrigin::Mod(k),
                    client_event::MAP_CLICK,
                    reference,
                    button,
                );
            }
            self.push_for(Source::Map, client_event::MAP_CLICK, reference, button);
            if !captured {
                self.push_for(Source::Player, client_event::MAP_CLICK, reference, button);
            }
            consumed = captured;
        }
        consumed
    }

    /// `Click` on node `serial`, `row` its value, with a map button's
    /// command.
    fn click(&mut self, serial: u64, row: i32) {
        let Some(record) = self.table.records.get(&serial) else {
            return;
        };
        let (owner, command) = (record.owner, record.command.clone());
        self.push_node_event(owner, client_event::CLICK, serial, row);
        self.commands.extend(command);
    }

    /// A mouse release (`button` 0 left, 1 right) at `x`, `y`: a held button
    /// comes up, and a node that held the pointer lets it go: `DragEnded`
    /// when it was dragged, `Click` when it was not and still takes one. Any
    /// other release gives no event (a press clicks, appendix 4.6).
    pub(crate) fn pointer_up(&mut self, gui: &Gui, x: i32, y: i32, button: u8) {
        if button != 0 {
            return;
        }
        if self.held.take().is_some() {
            self.looks += 1;
        }
        self.drag_to(x, y);
        let Some(drag) = self.drag else {
            return;
        };
        self.end_drag(true);
        let clicks = drag.told.is_none()
            && self.table.live(gui, drag.serial).is_some_and(|record| {
                record.clickable && gui.shown(record.node) && takes_press(gui, record)
            });
        if clicks {
            self.click(drag.serial, drag.row);
        }
        // Nothing hovered while the node held the pointer.
        self.point_at(gui, x, y);
        self.hover_at(gui, x, y);
    }

    /// The button the pointer is over at `x`, `y` now.
    fn point_at(&mut self, gui: &Gui, x: i32, y: i32) {
        let pointed = self.button_at(gui, x, y);
        if pointed != self.pointed {
            self.pointed = pointed;
            self.looks += 1;
        }
    }

    fn open_panels<'a>(&'a self, gui: &'a Gui) -> impl Iterator<Item = (&'a u64, &'a Record)> {
        self.table.records.iter().filter(|(_, record)| {
            record.dismissable != Dismissal::Never
                && gui.tree().kind(record.node).is_ok()
                && gui.shown(record.node)
        })
    }

    pub(super) fn panel_rects<'a>(&'a self, gui: &'a Gui) -> impl Iterator<Item = Rect> + 'a {
        self.open_panels(gui)
            .filter_map(|(_, record)| gui.tree().screen_rect(record.node).ok())
            .filter(|rect| rect.w > 0 && rect.h > 0)
    }

    /// Esc: `Dismiss` for each shown `Dismissable` node (1 or 2); true when
    /// there was one.
    pub(crate) fn key_escape(&mut self, gui: &Gui) -> bool {
        let dismissed: Vec<(u64, Owner)> = self
            .open_panels(gui)
            .map(|(serial, record)| (*serial, record.owner))
            .collect();
        for &(serial, owner) in &dismissed {
            self.push_node_event(owner, client_event::DISMISS, serial, -1);
        }
        !dismissed.is_empty()
    }

    /// Places the modules' and the map's nodes in `screen` (screen pixels)
    /// before the GUI is laid out and painted: each top-level node at its
    /// `Hold`, `X`, `Y`, `Width`, `Height`, a row's or a column's nodes one
    /// after another `Gap` apart (`ui::added_parts::flow`). A size left out
    /// is the node's own: its label's, its picture's, its rows'. A map's
    /// text part's `Value=` is brought up to date first.
    pub(crate) fn layout(&mut self, gui: &mut Gui, screen: Rect, measure: &dyn Measure) {
        let table = &mut self.table;
        table.prune(gui);
        for record in table.records.values() {
            if let Some(value) = record.value {
                let text = measure.value(value);
                if !matches!(gui.get(record.node, Prop::Text), Ok(Some(Value::Text(old))) if *old == text)
                {
                    let _ = gui.set(record.node, Prop::Text, Value::Text(text));
                }
            }
        }
        let line = measure.text("Ag").1.max(1);
        // Each node's size: the leaves', then the groups' from their parts.
        let mut sizes: HashMap<NodeId, (i32, i32)> = HashMap::new();
        for record in table
            .records
            .values_mut()
            .filter(|record| record.placed && !record.kind.group())
        {
            if record.kind == Kind::List {
                record.row_height = line;
            }
            let own = natural(gui, record, measure, line);
            sizes.insert(
                record.node,
                (
                    record.place.width.unwrap_or(own.0),
                    record.place.height.unwrap_or(own.1),
                ),
            );
        }
        let mut offsets: HashMap<NodeId, (i32, i32)> = HashMap::new();
        for record in table
            .records
            .values()
            .filter(|record| record.placed && record.kind.group())
        {
            let members: Vec<NodeId> = gui
                .tree()
                .children(record.node)
                .unwrap_or_default()
                .iter()
                .copied()
                .filter(|child| sizes.contains_key(child) && gui.shown(*child))
                .collect();
            let parts: Vec<[i32; 2]> = members
                .iter()
                .map(|child| {
                    let (w, h) = sizes[child];
                    [w, h]
                })
                .collect();
            let column = record.kind == Kind::Column;
            let wrap = if column {
                record.place.height
            } else {
                record.place.width
            };
            let (places, whole) = crate::ui::added_parts::flow(&parts, column, record.gap, wrap);
            for (child, [x, y]) in members.into_iter().zip(places) {
                offsets.insert(child, (x, y));
            }
            sizes.insert(
                record.node,
                (
                    record.place.width.unwrap_or(whole[0]),
                    record.place.height.unwrap_or(whole[1]),
                ),
            );
        }
        // Top-level nodes at their places; then the groups' parts in them.
        let mut rects: HashMap<NodeId, Rect> = HashMap::new();
        for record in table.records.values().filter(|record| record.placed) {
            if gui.tree().parent(record.node).ok().flatten().is_none() {
                let size = sizes.get(&record.node).copied().unwrap_or_default();
                rects.insert(record.node, record.place.rect_in(screen, size));
            }
        }
        for record in table.records.values().filter(|record| record.placed) {
            let (Some(&(dx, dy)), Some(parent)) = (
                offsets.get(&record.node),
                gui.tree().parent(record.node).ok().flatten(),
            ) else {
                continue;
            };
            let Some(&group) = rects.get(&parent) else {
                continue;
            };
            let (w, h) = sizes.get(&record.node).copied().unwrap_or_default();
            rects.insert(
                record.node,
                Rect::new(group.x.saturating_add(dx), group.y.saturating_add(dy), w, h),
            );
        }
        for (node, rect) in rects {
            if !matches!(gui.get(node, Prop::Rect), Ok(Some(Value::Rect(old))) if *old == rect) {
                let _ = gui.set(node, Prop::Rect, Value::Rect(rect));
            }
        }
        self.drop_lost_drag(gui);
        // A button that came, went, moved or was disabled under a still
        // pointer.
        if self.pointer_seen && !self.holds_pointer() {
            let Cursor { x, y, .. } = self.cursor;
            self.point_at(gui, x, y);
        }
    }

    /// Whether a map's text part shows a `Value=` ([`Measure::value`]),
    /// which the layout keeps up to date.
    pub(crate) fn shows_values(&self) -> bool {
        self.table
            .records
            .values()
            .any(|record| record.value.is_some())
    }

    /// Builds the map's own parts (`[VeraUI]`, RFC 10 "Static layouts") at
    /// match start, top level in [`Layer::Overlay`], the same for every
    /// side and out of the player's layout's reach; nothing under
    /// `MapUI=no`. `known` says which `Command=` names the game has
    /// (`presentation::layout_parts::command_named`). The lines the file
    /// could not use come back for the console.
    pub(crate) fn add_map_parts(
        &mut self,
        gui: &mut Gui,
        map: &IniFile,
        map_ui: MapUi,
        known: impl Fn(&str) -> bool,
    ) -> Vec<LayoutProblem> {
        if map_ui == MapUi::No {
            return Vec::new();
        }
        let (parts, problems) = crate::ui::match_layout::map_parts(map, known);
        let table = &mut self.table;
        let mut nodes: Vec<Option<NodeId>> = Vec::with_capacity(parts.len());
        for part in &parts {
            let (kind, setup): (Kind, Vec<(Prop, Value)>) = match &part.kind {
                AddedKind::Button { label, art, .. } => {
                    let mut setup = vec![(Prop::Label, Value::Text(label.clone()))];
                    setup.extend(art.clone().map(|art| (Prop::Art, Value::Text(art))));
                    (Kind::Button, setup)
                }
                AddedKind::Text {
                    shows: TextShows::Label(label),
                } => (Kind::Text, vec![(Prop::Label, Value::Text(label.clone()))]),
                AddedKind::Text {
                    shows: TextShows::Value(_),
                } => (Kind::Text, Vec::new()),
                AddedKind::Image { art } => {
                    (Kind::Image, vec![(Prop::Art, Value::Text(art.clone()))])
                }
                AddedKind::Bar => (Kind::Bar, Vec::new()),
                AddedKind::List => (Kind::List, Vec::new()),
                AddedKind::Group { column: true, .. } => (Kind::Column, Vec::new()),
                AddedKind::Group { column: false, .. } => (Kind::Row, Vec::new()),
                // Build pictures show in the sidebar alone, which a map's
                // parts are not in (`map_parts` refuses them).
                AddedKind::CameoGrid { .. } => {
                    nodes.push(None);
                    continue;
                }
            };
            let made = match part.holder {
                Holder::Group(group) => match nodes.get(group).copied().flatten() {
                    Some(parent) => gui.create_by(kind.gui(), Some(parent), MAP_LAYOUT),
                    None => {
                        nodes.push(None);
                        continue;
                    }
                },
                Holder::Field | Holder::Side => {
                    gui.create_root(Layer::Overlay, MAP_LAYOUT, kind.gui())
                }
            };
            let Ok(node) = made else {
                nodes.push(None);
                continue;
            };
            let name = part
                .section
                .split_once('.')
                .map_or(part.section.as_str(), |(_, name)| name);
            let _ = gui.set(node, Prop::Name, Value::Text(name.to_owned()));
            for (prop, value) in setup {
                // Its picture is found with the match's first frame's.
                if let (Prop::Art, Value::Text(art)) = (prop, &value)
                    && !art.is_empty()
                {
                    self.named_art.push(art.clone());
                }
                let _ = gui.set(node, prop, value);
            }
            let mut record = Record::new(node, kind, Owner::Map, true);
            record.place = Place::from_box(part.place);
            match &part.kind {
                AddedKind::Button { command, .. } => record.command = command.clone(),
                AddedKind::Text {
                    shows: TextShows::Value(value),
                } => record.value = Some(*value),
                AddedKind::Group { gap, .. } => record.gap = *gap,
                _ => {}
            }
            table.add(record);
            nodes.push(Some(node));
        }
        problems
    }
}

/// `client_set_bytes(Name)` on node `serial`, whose writer was checked:
/// a module names a node it made, once, and the name is unique among its
/// source's nodes (the map's module's and `[VeraUI]` parts count as one,
/// as `client_node_find` looks them up). An empty name, a second name, a
/// name taken, or a node of the engine, of `veraui.ini` or of the other
/// module: `Refused`. `veraui.ini` and `[VeraUI]` parts keep their part
/// names, read only.
fn name_for_origin(
    gui: &mut Gui,
    table: &Table,
    slot_origin: super::SlotOrigin,
    serial: u64,
    text: &str,
) -> Status {
    let Some(record) = table.records.get(&serial) else {
        return Status::Gone;
    };
    let node = record.node;
    let named = |node: NodeId| matches!(gui.get(node, Prop::Name), Ok(Some(Value::Text(_))));
    let node_origin = gui.origin(node).ok().and_then(slot_origin_of);
    let owned_here = node_origin == Some(slot_origin)
        || (slot_origin == super::SlotOrigin::Map && gui.origin(node) == Ok(MAP_LAYOUT));
    if text.is_empty() || !owned_here || named(node) {
        return Status::Refused;
    }
    let own = Owner::for_slot_origin(slot_origin);
    let taken = table.records.values().any(|other| {
        other.owner == own
            && matches!(
                gui.get(other.node, Prop::Name),
                Ok(Some(Value::Text(name))) if name.eq_ignore_ascii_case(text)
            )
    });
    if taken {
        return Status::Refused;
    }
    match gui.set(node, Prop::Name, Value::Text(text.to_owned())) {
        Ok(()) => Status::Ok,
        Err(refused) => status_of(refused),
    }
}

/// The topmost node at `x`, `y` that takes a press.
fn pressed_at(table: &Table, gui: &Gui, x: i32, y: i32) -> Option<NodeId> {
    gui.top_at(&POINTER_LAYERS, x, y, |id| {
        table
            .of_node(id)
            .is_some_and(|record| takes_press(gui, record))
    })
}

/// Whether a press on `record`'s node is the node's: a `Clickable` or
/// `Draggable` one, an enabled one for a button or a list.
fn takes_press(gui: &Gui, record: &Record) -> bool {
    (record.clickable || record.draggable)
        && (!matches!(record.kind, Kind::Button | Kind::List) || gui.enabled(record.node))
}

/// The modules that hear what happens on a node of `owner`: a player
/// co-pilot its own nodes' events alone, the mod's and the map's those of
/// every other node.
fn listeners(owner: Owner) -> &'static [Source] {
    match owner {
        Owner::Player => &[Source::Player],
        Owner::Engine | Owner::Mod | Owner::ModLayer(_) | Owner::Map => {
            &[Source::Mod, Source::Map]
        }
    }
}

/// An event without data (appendix, `ClientEventRecord`).
fn event(kind: i32, reference: i64, id: i32, value: i32) -> ClientEvent {
    ClientEvent {
        kind,
        source: Source::Mod,
        reference,
        id,
        value,
        data: Vec::new(),
    }
}

/// The module whose node `node` is.
#[cfg(test)]
fn made_by(gui: &Gui, node: NodeId) -> Option<Source> {
    match gui.origin(node) {
        Ok(MOD_MODULE) => Some(Source::Mod),
        Ok(Origin::External(n)) if (100..132).contains(&n) => Some(Source::Mod),
        Ok(MAP_MODULE) => Some(Source::Map),
        Ok(PLAYER_MODULE) => Some(Source::Player),
        _ => None,
    }
}

/// What a GUI refusal tells a module.
fn status_of(refused: Refused) -> Status {
    match refused {
        Refused::NotFound | Refused::Stale => Status::Gone,
        Refused::WrongKind | Refused::Limit | Refused::Denied => Status::Refused,
    }
}

/// A placed leaf node's own size.
fn natural(gui: &Gui, record: &Record, measure: &dyn Measure, line: i32) -> (i32, i32) {
    let text = |prop: Prop| match gui.get(record.node, prop) {
        Ok(Some(Value::Text(text))) => Some(text.as_str()),
        _ => None,
    };
    let label = || text(Prop::Text).or_else(|| text(Prop::Label)).unwrap_or("");
    let art = || {
        text(Prop::Art)
            .filter(|art| !art.is_empty())
            .and_then(|art| measure.art(art))
    };
    match record.kind {
        Kind::Text => measure.text(label()),
        Kind::Button => art().unwrap_or_else(|| {
            let (w, h) = measure.text(label());
            (w + 2 * BUTTON_PAD.0, h + 2 * BUTTON_PAD.1)
        }),
        Kind::Image => art().unwrap_or((0, 0)),
        Kind::Bar => BAR_SIZE,
        Kind::List => match gui.get(record.node, Prop::Items) {
            Ok(Some(Value::Items(items))) => (
                items
                    .iter()
                    .map(|item| measure.text(item).0)
                    .max()
                    .unwrap_or(0),
                line.saturating_mul(items.len() as i32),
            ),
            _ => (0, 0),
        },
        Kind::Row
        | Kind::Column
        | Kind::Group
        | Kind::Other
        | Kind::Decoration
        | Kind::MapMarker => (0, 0),
    }
}

/// The list row at screen `y` within list `node`, among its `Items`.
fn list_row(gui: &Gui, node: NodeId, y: i32, row_height: i32) -> Option<usize> {
    let rows = match gui.get(node, Prop::Items) {
        Ok(Some(Value::Items(items))) => items.len(),
        _ => 0,
    };
    let rect = gui.tree().screen_hit_rect(node).ok()?;
    let height = if row_height > 0 {
        row_height
    } else {
        rect.h.checked_div(rows as i32)?
    };
    let row = usize::try_from(y.checked_sub(rect.y)?.checked_div(height)?).ok()?;
    (row < rows).then_some(row)
}

/// `client_get` of a decoration's or marker's number property.
fn attached_get(attached: &Attached, prop: NodeProp) -> (i64, Status) {
    let value = match prop {
        NodeProp::Anchor => attached.anchor,
        NodeProp::X => i64::from(attached.x),
        NodeProp::Y => i64::from(attached.y),
        NodeProp::Visible => i64::from(attached.visible),
        NodeProp::Tint => attached.tint.map_or(-1, i64::from),
        NodeProp::TintIntensity => attached.intensity,
        NodeProp::HideAnchor => i64::from(attached.hide_anchor),
        NodeProp::Number => match attached.number {
            Some(number) => number,
            None => return (0, Status::Refused),
        },
        NodeProp::Width => i64::from(attached.radius),
        NodeProp::Hold => i64::from(attached.place),
        _ => return (0, Status::Unsupported),
    };
    (value, Status::Ok)
}

/// A `Tint` as a module writes it: `0xRRGGBB`, -1 for none; any other is
/// `Refused`.
fn tint(value: i64) -> Result<Option<u32>, Status> {
    match u32::try_from(value) {
        Ok(rgb) if rgb <= 0xFF_FFFF => Ok(Some(rgb)),
        _ if value == -1 => Ok(None),
        _ => Err(Status::Refused),
    }
}

/// `client_set` of a decoration's or marker's number property. `Anchor` is
/// an object reference for a decoration, a cell or object reference for a
/// marker (0 clears it); `Tint` -1 clears the colour.
fn attached_write(
    attached: &mut Attached,
    kind: Kind,
    prop: NodeProp,
    value: i64,
) -> Result<Status, Invalid> {
    let decoration = kind == Kind::Decoration;
    match prop {
        NodeProp::Anchor => {
            let reference_kind = value >> 48;
            let fits = value == 0
                || (value > 0
                    && (reference_kind == 0 && value & ((1 << 46) | (1 << 47)) == 0
                        || !decoration && reference_kind == 2));
            if !fits {
                return Ok(Status::Refused);
            }
            attached.anchor = value;
        }
        NodeProp::X => attached.x = value.clamp(-FAR, FAR) as i32,
        NodeProp::Y => attached.y = value.clamp(-FAR, FAR) as i32,
        NodeProp::Visible => attached.visible = value != 0,
        NodeProp::Tint => match tint(value) {
            Ok(tint) => attached.tint = tint,
            Err(status) => return Ok(status),
        },
        NodeProp::TintIntensity if decoration => attached.intensity = value.clamp(-(1 << 20), 1 << 20),
        NodeProp::HideAnchor if decoration => attached.hide_anchor = value != 0,
        NodeProp::Number => attached.number = Some(value),
        NodeProp::Width if !decoration => attached.radius = value.clamp(0, 1 << 20) as i32,
        NodeProp::Hold if !decoration => match u8::try_from(value) {
            Ok(place @ 0..=2) => attached.place = place,
            _ => return Err(Invalid(format!("MapMarker Hold {value}"))),
        },
        _ => return Ok(Status::Unsupported),
    }
    Ok(Status::Ok)
}

/// A marker's `Items`: one `x,y` cell a line.
fn marker_cells(text: &str) -> Option<Vec<(u16, u16)>> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(256)
        .map(|line| {
            let (x, y) = line.split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        })
        .collect()
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use vera20k_wasm_ext::property_id;

    fn prop(name: &str) -> i32 {
        property_id(name).unwrap_or_else(|| panic!("{name} is a property"))
    }

    fn init(name: &str, value: i64) -> NodeInit {
        NodeInit {
            prop: prop(name),
            value,
        }
    }

    const CURSOR: i64 = (REF_KIND_CLIENT_GLOBAL << 48) | CLIENT_CURSOR;

    /// Every label 6 pixels a character and 10 tall; every picture 30x20.
    struct Fixed;

    impl Measure for Fixed {
        fn text(&self, label: &str) -> (i32, i32) {
            (6 * label.chars().count() as i32, 10)
        }
        fn art(&self, _: &str) -> Option<(i32, i32)> {
            Some((30, 20))
        }
        fn value(&self, value: TextValue) -> String {
            value.name().to_owned()
        }
    }

    const SCREEN: Rect = Rect::new(0, 0, 800, 600);

    #[test]
    fn auto_commander_labels_belong_only_to_its_own_buttons() {
        let mut tree = UiTree::new();
        let mut gui = Gui::new(256);
        tree.set_player(Some("Auto Commander 0.1.0.wasm"));
        let set = |tree: &mut UiTree, gui: &mut Gui, source, kind, text: &str| {
            let (handle, status) = tree
                .create(gui, source, MapUi::Overlay, kind, 0, &[])
                .unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(
                tree.set_bytes(
                    gui,
                    source,
                    MapUi::Overlay,
                    handle,
                    prop("Label"),
                    text.as_bytes()
                )
                .unwrap(),
                Status::Ok
            );
            gui.get(node_of(tree, handle), Prop::Label)
                .unwrap()
                .cloned()
        };
        let settings = |tree: &mut UiTree, gui: &mut Gui, source| {
            set(tree, gui, source, node_kind::BUTTON, "Settings")
        };
        for source in [Source::Map, Source::Mod] {
            assert_eq!(
                settings(&mut tree, &mut gui, source),
                Some(Value::Text("Settings".into()))
            );
        }
        assert_eq!(
            set(
                &mut tree,
                &mut gui,
                Source::Player,
                node_kind::TEXT,
                "Close"
            ),
            Some(Value::Text("Close".into()))
        );
        assert_eq!(
            set(
                &mut tree,
                &mut gui,
                Source::Player,
                node_kind::BUTTON,
                "New task"
            ),
            Some(Value::Text("New task".into()))
        );
        assert_eq!(
            settings(&mut tree, &mut gui, Source::Player),
            Some(Value::Text("VERA:AutoCommanderSettings".into()))
        );
        tree.remove_source(&mut gui, Source::Player);
        assert_eq!(tree.cap(&gui, Source::Player), 0);
        tree.set_player(Some("Another Helper 0.1.0.wasm"));
        assert_eq!(
            settings(&mut tree, &mut gui, Source::Player),
            Some(Value::Text("Settings".into()))
        );
    }

    #[test]
    fn auto_commander_button_keys_round_trip_the_published_captions() {
        let labels = PlayerLabels::for_file("Auto Commander 0.1.0.wasm");
        let texts = crate::i18n::shipped_texts(|key| {
            key.starts_with("VERA:AUTOCOMMANDER") && key != "VERA:AUTOCOMMANDERABOUT"
        });
        let english: Vec<_> = texts.iter().filter(|(tag, _, _)| tag == "en").collect();
        assert_eq!(english.len(), 12);
        for (_, key, text) in english {
            assert_eq!(labels.button(text).to_ascii_uppercase(), *key);
        }
    }

    fn node_of(tree: &UiTree, handle: i64) -> NodeId {
        let Some(Target::Node(serial)) = target(handle) else {
            panic!("{handle:#x} is a node");
        };
        tree.table.records[&serial].node
    }

    fn events(tree: &mut UiTree, source: Source) -> Vec<(i32, i64, i32)> {
        let mut all = tree.take_events();
        std::mem::take(&mut all[source as usize])
            .into_iter()
            .map(|event| (event.kind, event.reference, event.value))
            .collect()
    }

    /// A decoration takes an object anchor and its display properties,
    /// is held off the layout and listed for the battlefield layer; a
    /// marker takes a cell anchor and its line's cells. A house is no
    /// anchor, a decoration nests under nothing and a bad line is refused.
    #[test]
    fn decorations_and_markers_hold_their_display() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let object = 77;
        let (decoration, status) = tree
            .create(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                node_kind::DECORATION,
                0,
                &[init("Anchor", object), init("Tint", 0xFF_0000), init("Number", 3)],
            )
            .unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(
            gui.get(node_of(&tree, decoration), Prop::Visible),
            Ok(Some(&Value::Bool(false))),
            "held, not laid out"
        );
        assert_eq!(
            tree.get(&gui, Source::Map, decoration, prop("Anchor")).unwrap(),
            (object, Status::Ok)
        );
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, decoration, prop("HideAnchor"), 1)
                .unwrap(),
            Status::Ok
        );
        // A house reference is no object.
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, decoration, prop("Anchor"), 1 << 47)
                .unwrap(),
            Status::Refused
        );
        let (marker, _) = tree
            .create(&mut gui, Source::Map, MapUi::Overlay, node_kind::MAP_MARKER, 0, &[])
            .unwrap();
        let cell = (2 << 48) | (10 << 16) | 12;
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, marker, prop("Anchor"), cell)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.set_bytes(&mut gui, Source::Map, MapUi::Overlay, marker, prop("Items"), b"11,12\n12,13")
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.set_bytes(&mut gui, Source::Map, MapUi::Overlay, marker, prop("Items"), b"11")
                .unwrap(),
            Status::Refused
        );
        let shown = tree.attached();
        assert_eq!(shown.len(), 2);
        let (is_decoration, first) = &shown[0];
        assert!(*is_decoration);
        assert_eq!((first.anchor, first.tint, first.number, first.hide_anchor), (object, Some(0xFF_0000), Some(3), true));
        assert_eq!(shown[1].1.cells, [(11, 12), (12, 13)]);
        assert_eq!(
            tree.create(&mut gui, Source::Map, MapUi::Overlay, node_kind::DECORATION, marker, &[])
                .unwrap(),
            (0, Status::Refused)
        );
        let revision = tree.attached_revision();
        tree.remove(&mut gui, Source::Map, MapUi::Overlay, decoration).unwrap();
        assert_eq!(tree.attached().len(), 1);
        assert!(tree.attached_revision() > revision);
    }

    #[test]
    fn a_handle_is_a_kind_5_reference_and_gone_once_removed() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let (button, status) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::BUTTON,
                0,
                &[init("X", 10)],
            )
            .unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!((button >> 48) & 0x1F, REF_KIND_NODE);
        assert_eq!(button & PAYLOAD, 1);
        assert_eq!(gui.origin(node_of(&tree, button)), Ok(MOD_MODULE));
        assert_eq!(gui.layer(node_of(&tree, button)), Ok(Layer::Panels));
        assert_eq!(
            tree.get(&gui, Source::Mod, button, prop("X")).unwrap(),
            (10, Status::Ok)
        );
        // A button takes clicks unless told otherwise.
        assert_eq!(
            tree.get(&gui, Source::Mod, button, prop("Clickable")).unwrap(),
            (1, Status::Ok)
        );
        assert_eq!(
            tree.remove(&mut gui, Source::Mod, MapUi::Overlay, button)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, button, prop("X")).unwrap(),
            (0, Status::Gone)
        );
        assert_eq!(tree.made.values().sum::<usize>(), 0);
        // A cameo grid is the layout's alone; an unknown kind is invalid.
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::CAMEO_GRID,
                0,
                &[]
            )
            .unwrap(),
            (0, Status::Unsupported)
        );
        assert!(
            tree.create(&mut gui, Source::Mod, MapUi::Overlay, 99, 0, &[])
                .is_err()
        );
        assert!(tree.get(&gui, Source::Mod, button, -1).is_err());
    }

    #[test]
    fn the_map_writes_only_its_own_nodes_under_overlay() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let (panel, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::ROW,
                0,
                &[],
            )
            .unwrap();
        let (own, _) = tree
            .create(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[],
            )
            .unwrap();
        // The map's top-level nodes are drawn above the match interface.
        assert_eq!(gui.layer(node_of(&tree, own)), Ok(Layer::Overlay));
        let visible = prop("Visible");
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, panel, visible, 0)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.get(&gui, Source::Map, panel, visible).unwrap(),
            (1, Status::Ok)
        );
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                node_kind::TEXT,
                panel,
                &[]
            )
            .unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(
            tree.remove(&mut gui, Source::Map, MapUi::Overlay, panel)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, own, visible, 0)
                .unwrap(),
            Status::Ok
        );
        // `MapUI=full` gives the map the mod's rights, and its top level
        // is the mod's.
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Full, panel, visible, 0)
                .unwrap(),
            Status::Ok
        );
        let (full, _) = tree
            .create(&mut gui, Source::Map, MapUi::Full, node_kind::TEXT, 0, &[])
            .unwrap();
        assert_eq!(gui.layer(node_of(&tree, full)), Ok(Layer::Panels));
        // The mod writes the map's nodes.
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, own, visible, 1)
                .unwrap(),
            Status::Ok
        );
        // Rows and columns do not nest.
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::COLUMN,
                panel,
                &[]
            )
            .unwrap(),
            (0, Status::Unsupported)
        );
        // Unloading the map's module takes its nodes away, not the mod's.
        tree.remove_source(&mut gui, Source::Map);
        assert_eq!(
            tree.get(&gui, Source::Mod, own, visible).unwrap(),
            (0, Status::Gone)
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, panel, visible).unwrap(),
            (0, Status::Ok)
        );
    }

    #[test]
    fn each_module_holds_at_most_its_share_of_nodes() {
        // Without a co-pilot loaded, mod and map each keep their full half of
        // the non-host share (12 of 16 -> 6 each).
        let (mut gui, mut tree) = (Gui::new(16), UiTree::new());
        for _ in 0..6 {
            let (_, status) = tree
                .create(
                    &mut gui,
                    Source::Mod,
                    MapUi::Overlay,
                    node_kind::TEXT,
                    0,
                    &[],
                )
                .unwrap();
            assert_eq!(status, Status::Ok);
        }
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[]
            )
            .unwrap(),
            (0, Status::Refused)
        );
        let (_, status) = tree
            .create(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[],
            )
            .unwrap();
        assert_eq!(status, Status::Ok);

        // With a co-pilot loaded, the player slot receives its bounded slice
        // (12 / 6 = 2) and mod/map split the rest (5 each).
        let (mut gui, mut tree) = (Gui::new(16), UiTree::new());
        tree.set_player(Some("test.wasm"));
        for _ in 0..2 {
            let (_, status) = tree
                .create(
                    &mut gui,
                    Source::Player,
                    MapUi::Overlay,
                    node_kind::TEXT,
                    0,
                    &[],
                )
                .unwrap();
            assert_eq!(status, Status::Ok);
        }
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Player,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[]
            )
            .unwrap(),
            (0, Status::Refused)
        );
        for _ in 0..5 {
            let (_, status) = tree
                .create(
                    &mut gui,
                    Source::Mod,
                    MapUi::Overlay,
                    node_kind::TEXT,
                    0,
                    &[],
                )
                .unwrap();
            assert_eq!(status, Status::Ok);
        }
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[]
            )
            .unwrap(),
            (0, Status::Refused)
        );
    }

    #[test]
    fn map_parts_are_skipped_under_map_ui_no() {
        let (mut gui, mut tree) = (Gui::new(64), UiTree::new());
        let map = IniFile::from_str("[VeraUI]\nParts=Buy\n[VeraUI.Buy]\nType=Button\nLabel=Buy\n");
        tree.add_map_parts(&mut gui, &map, MapUi::No, |_| true);
        assert!(gui.roots(Layer::Overlay).is_empty());
        assert_eq!(tree.find(&gui, Source::Map, "Buy"), (0, Status::NotFound));
        // Under no policy may the map module make nodes then.
        assert_eq!(
            tree.create(&mut gui, Source::Map, MapUi::No, node_kind::TEXT, 0, &[])
                .unwrap(),
            (0, Status::Refused)
        );
    }

    #[test]
    fn the_cursor_and_hover_follow_the_pointer() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let (text, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::TEXT,
                0,
                &[init("Width", 20), init("Height", 20), init("Hoverable", 1)],
            )
            .unwrap();
        tree.layout(&mut gui, SCREEN, &Fixed);
        tree.pointer_move(&gui, 5, 6, Some((7, 8)));
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, prop("X")).unwrap(),
            (5, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, prop("Y")).unwrap(),
            (6, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, prop("Cell")).unwrap(),
            (cell_ref((7, 8)), Status::Ok)
        );
        tree.pointer_move(&gui, 6, 6, Some((7, 8)));
        tree.pointer_move(&gui, 50, 50, None);
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, prop("Cell")).unwrap(),
            (0, Status::Ok)
        );
        assert_eq!(
            events(&mut tree, Source::Mod),
            [
                (client_event::HOVER, text, 1),
                (client_event::HOVER, text, 0)
            ]
        );
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, CURSOR, prop("X"), 1)
                .unwrap(),
            Status::Refused
        );
    }

    /// A panel (0,0)-(100,20) with a button at (60,0)-(80,20) over it, both
    /// `Draggable`, and a `Hoverable` text at (200,0)-(220,20).
    fn draggable_panel(gui: &mut Gui, tree: &mut UiTree) -> [i64; 3] {
        let mut make = |kind, x: i64, width: i64, extra: NodeInit| {
            tree.create(
                gui,
                Source::Mod,
                MapUi::Overlay,
                kind,
                0,
                &[init("X", x), init("Width", width), init("Height", 20), extra],
            )
            .unwrap()
            .0
        };
        let nodes = [
            make(node_kind::IMAGE, 0, 100, init("Draggable", 1)),
            make(node_kind::BUTTON, 60, 20, init("Draggable", 1)),
            make(node_kind::TEXT, 200, 20, init("Hoverable", 1)),
        ];
        tree.layout(gui, SCREEN, &Fixed);
        nodes
    }

    /// The drags' events as (kind, node, id, value).
    fn drags(tree: &mut UiTree) -> Vec<(i32, i64, i32, i32)> {
        let mut all = tree.take_events();
        std::mem::take(&mut all[Source::Mod as usize])
            .into_iter()
            .map(|event| (event.kind, event.reference, event.id, event.value))
            .collect()
    }

    /// A `Draggable` node holds the pointer from the press to the release,
    /// wherever it goes: the drag starts once the pointer moved, at the
    /// press; its moves come as one until something else happens; nothing
    /// else is hovered or pressed meanwhile.
    #[test]
    fn a_draggable_node_holds_the_pointer_until_the_release() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let [panel, _, text] = draggable_panel(&mut gui, &mut tree);
        assert!(!tree.holds_pointer());
        assert!(tree.pointer_down(&mut gui, 10, 10, 0, Some((1, 1))), "the map has no part of it");
        assert!(tree.holds_pointer());
        tree.pointer_move(&gui, 13, 7, None);
        assert_eq!(drags(&mut tree), [], "still a click");
        tree.pointer_move(&gui, 14, 10, None);
        tree.pointer_move(&gui, 90, 40, None);
        // Over the hoverable text, over the map and off the screen.
        tree.pointer_move(&gui, 210, 10, None);
        assert!(tree.pointer_down(&mut gui, 210, 10, 1, Some((2, 2))), "a right press is taken");
        tree.pointer_move(&gui, 500, -30, Some((3, 3)));
        assert_eq!(
            drags(&mut tree),
            [
                (client_event::DRAG_STARTED, panel, 10, 10),
                (client_event::DRAG_MOVED, panel, 500, -30),
            ]
        );
        tree.pointer_up(&gui, 210, 10, 0);
        assert!(!tree.holds_pointer());
        assert_eq!(
            drags(&mut tree),
            [
                (client_event::DRAG_MOVED, panel, 210, 10),
                (client_event::DRAG_ENDED, panel, -1, 1),
                (client_event::HOVER, text, -1, 1),
            ]
        );
        // The next release is not its.
        tree.pointer_up(&gui, 210, 10, 0);
        assert_eq!(drags(&mut tree), []);
    }

    /// A node both `Clickable` and `Draggable` clicks on the release when it
    /// was not dragged, and only then; a button dragged comes up.
    #[test]
    fn a_draggable_button_clicks_when_it_was_not_dragged() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let [_, button, _] = draggable_panel(&mut gui, &mut tree);
        let node = node_of(&tree, button);
        tree.pointer_move(&gui, 70, 10, None);
        assert!(tree.pointer_down(&mut gui, 70, 10, 0, None));
        assert_eq!(drags(&mut tree), [], "not on the press");
        assert!(tree.button_look(node).pressed);
        tree.pointer_up(&gui, 72, 10, 0);
        assert_eq!(drags(&mut tree), [(client_event::CLICK, button, -1, -1)]);
        assert!(!tree.button_look(node).pressed);

        assert!(tree.pointer_down(&mut gui, 70, 10, 0, None));
        tree.pointer_move(&gui, 70, 20, None);
        assert_eq!(tree.button_look(node), ButtonLook::default());
        // Back where it was pressed, it is still a drag.
        tree.pointer_up(&gui, 70, 10, 0);
        assert_eq!(
            drags(&mut tree),
            [
                (client_event::DRAG_STARTED, button, 70, 10),
                (client_event::DRAG_MOVED, button, 70, 10),
                (client_event::DRAG_ENDED, button, -1, 1),
            ]
        );
        // Disabled, it takes no press: the panel under it does.
        tree.set(&mut gui, Source::Mod, MapUi::Overlay, button, prop("Enabled"), 0)
            .unwrap();
        assert!(tree.pointer_down(&mut gui, 70, 10, 0, None));
        tree.pointer_up(&gui, 70, 10, 0);
        assert_eq!(drags(&mut tree), [], "the panel takes no click");
    }

    /// A drag whose release never comes ends with value 0: the game took the
    /// pointer, the node was hidden or removed, or another press came.
    #[test]
    fn a_drag_without_its_release_ends_unreleased() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let [panel, button, _] = draggable_panel(&mut gui, &mut tree);
        let ended = (client_event::DRAG_ENDED, panel, -1, 0);
        let drag = |gui: &mut Gui, tree: &mut UiTree| {
            assert!(tree.pointer_down(gui, 10, 10, 0, None));
            tree.pointer_move(gui, 30, 10, None);
        };
        drag(&mut gui, &mut tree);
        tree.cancel_pointer();
        assert!(!tree.holds_pointer());
        assert_eq!(drags(&mut tree).last(), Some(&ended));
        // Its release, late, is nothing's.
        tree.pointer_up(&gui, 30, 10, 0);
        assert_eq!(drags(&mut tree), []);

        drag(&mut gui, &mut tree);
        drag(&mut gui, &mut tree);
        assert_eq!(drags(&mut tree).iter().filter(|event| **event == ended).count(), 1);
        for (name, value) in [("Visible", 0), ("Visible", 1), ("Draggable", 0), ("Draggable", 1)] {
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, panel, prop(name), value)
                .unwrap();
            tree.layout(&mut gui, SCREEN, &Fixed);
            assert_eq!(drags(&mut tree).last() == Some(&ended), value == 0, "{name} {value}");
            if value == 1 {
                drag(&mut gui, &mut tree);
            }
        }
        tree.remove(&mut gui, Source::Mod, MapUi::Overlay, panel).unwrap();
        tree.layout(&mut gui, SCREEN, &Fixed);
        assert_eq!(drags(&mut tree).last(), Some(&ended));
        // A press that never became a drag ends in silence.
        assert!(tree.pointer_down(&mut gui, 70, 10, 0, None));
        assert!(tree.holds_pointer());
        tree.cancel_pointer();
        assert_eq!(drags(&mut tree), []);
        // A module that is gone hears nothing more, and holds nothing.
        assert!(tree.pointer_down(&mut gui, 70, 10, 0, None));
        tree.pointer_move(&gui, 90, 10, None);
        tree.remove_source(&mut gui, Source::Mod);
        assert!(!tree.holds_pointer());
        assert_eq!(drags(&mut tree), []);
        assert_eq!(
            tree.get(&gui, Source::Mod, button, prop("Draggable")).unwrap(),
            (0, Status::Gone)
        );
    }

    /// Over a node that takes a press the pointer is the interface's, and
    /// over another it is the game's.
    #[test]
    fn the_pointer_is_over_the_nodes_that_take_a_press() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        assert!(!tree.over_node(&gui), "no pointer yet");
        let [panel, ..] = draggable_panel(&mut gui, &mut tree);
        for (x, over) in [(10, true), (150, false), (210, false), (99, true)] {
            tree.pointer_move(&gui, x, 10, None);
            assert_eq!(tree.over_node(&gui), over, "x {x}");
        }
        assert!(tree.pointer_down(&mut gui, 10, 10, 0, None));
        tree.pointer_move(&gui, 400, 300, None);
        assert!(tree.over_node(&gui), "held");
        assert_eq!(drags(&mut tree).last().unwrap().1, panel);
    }

    /// A module's nodes say how their pictures sit on them and what colour
    /// they draw in, and each change is a redraw; the engine's own nodes
    /// neither drag nor look otherwise than it draws them.
    #[test]
    fn a_module_s_nodes_say_how_they_look() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let [image, button, text] = draggable_panel(&mut gui, &mut tree);
        let mut write = |tree: &mut UiTree, node, name, value| {
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, node, prop(name), value)
                .unwrap()
        };
        for (node, name, value, status) in [
            (image, "ArtFit", 1, Status::Ok),
            (image, "ArtFit", 2, Status::Ok),
            (image, "ArtFit", 3, Status::Refused),
            (image, "ArtFit", 0, Status::Ok),
            (button, "ArtFit", 1, Status::Ok),
            (text, "ArtFit", 1, Status::Unsupported),
            (image, "Tint", 0xFF_0000, Status::Unsupported),
            (button, "Tint", 0x00_FF00, Status::Ok),
            (text, "Tint", 0xFF_FFFF, Status::Ok),
            (text, "Tint", 0x100_0000, Status::Refused),
            (text, "Tint", -2, Status::Refused),
            (text, "Tint", -1, Status::Ok),
        ] {
            let looks = tree.looks();
            assert_eq!(write(&mut tree, node, name, value), status, "{name} {value}");
            assert_eq!(tree.looks() != looks, status == Status::Ok, "{name} {value}");
            write(&mut tree, node, name, value);
            let again = tree.looks();
            assert_eq!(again, looks + u64::from(status == Status::Ok), "written again");
        }
        assert_eq!(tree.art_fit(node_of(&tree, image)), ArtFit::Own);
        assert_eq!(tree.art_fit(node_of(&tree, button)), ArtFit::Stretch);
        assert_eq!(tree.tint(node_of(&tree, button)), Some(0x00_FF00));
        assert_eq!(tree.tint(node_of(&tree, text)), None);
        for (node, name, value) in [
            (button, "ArtFit", 1),
            (button, "Tint", 0x00_FF00),
            (text, "Tint", -1),
        ] {
            assert_eq!(
                tree.get(&gui, Source::Mod, node, prop(name)).unwrap(),
                (value, Status::Ok),
                "{name}"
            );
        }

        let chrome = gui.create(NodeKind::Dialog, None).unwrap();
        let engine = gui.create(NodeKind::Button, Some(chrome)).unwrap();
        gui.set(engine, Prop::Name, Value::Text("EngineBtn".into()))
            .unwrap();
        let (engine, _) = tree.find(&gui, Source::Mod, "EngineBtn");
        for name in ["Draggable", "ArtFit", "Tint"] {
            assert_eq!(
                tree.set(&mut gui, Source::Mod, MapUi::Overlay, engine, prop(name), 1)
                    .unwrap(),
                Status::Unsupported,
                "{name}"
            );
            assert_eq!(
                tree.get(&gui, Source::Mod, engine, prop(name)).unwrap(),
                (0, Status::Unsupported),
                "{name}"
            );
        }
    }

    /// `Dismissable` 1 is a press outside or Esc, 2 Esc alone.
    #[test]
    fn a_panel_can_be_dismissed_by_esc_alone() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let (panel, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::IMAGE,
                0,
                &[init("Width", 20), init("Height", 20), init("Dismissable", 2)],
            )
            .unwrap();
        tree.layout(&mut gui, SCREEN, &Fixed);
        let dismissable = prop("Dismissable");
        assert_eq!(
            tree.panel_rects(&gui).collect::<Vec<_>>(),
            [Rect::new(0, 0, 20, 20)]
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, panel, dismissable).unwrap(),
            (2, Status::Ok)
        );
        assert!(!tree.pointer_down(&mut gui, 200, 200, 0, Some((4, 5))));
        assert_eq!(
            events(&mut tree, Source::Mod),
            [(client_event::MAP_CLICK, cell_ref((4, 5)), 0)]
        );
        assert!(tree.key_escape(&gui));
        assert_eq!(
            events(&mut tree, Source::Mod),
            [(client_event::DISMISS, panel, -1)]
        );
        tree.set(&mut gui, Source::Mod, MapUi::Overlay, panel, dismissable, 1)
            .unwrap();
        assert!(tree.pointer_down(&mut gui, 200, 200, 0, Some((4, 5))));
        assert_eq!(
            events(&mut tree, Source::Mod),
            [(client_event::DISMISS, panel, -1)]
        );
        tree.set(
            &mut gui,
            Source::Mod,
            MapUi::Overlay,
            panel,
            prop("Visible"),
            0,
        )
        .unwrap();
        assert!(tree.panel_rects(&gui).next().is_none());
    }

    #[test]
    fn item_tooltips_on_a_native_grid_add_to_a_type_s_tip() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        let chrome = gui.create(NodeKind::Dialog, None).unwrap();
        let grid = gui.create(NodeKind::Panel, Some(chrome)).unwrap();
        gui.set(grid, Prop::Name, Value::Text("Cameos".into()))
            .unwrap();
        assert_eq!(tree.item_tooltip(grid, "MTNK"), None);
        let (cameos, _) = tree.find(&gui, Source::Mod, "Cameos");
        assert_eq!(
            tree.set_bytes(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                cameos,
                prop("ItemTooltips"),
                b"MTNK=Veteran crews\r\nHTNK = \nE1=Cheap=fast\n"
            )
            .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.item_tooltip(grid, "mtnk").as_deref(),
            Some("Veteran crews")
        );
        assert_eq!(tree.item_tooltip(grid, "E1").as_deref(), Some("Cheap=fast"));
        assert_eq!(tree.item_tooltip(grid, "HTNK"), None);
        assert_eq!(tree.item_tooltip(grid, "SREF"), None);
        // The map's module under overlay may not write the native grid.
        assert_eq!(
            tree.set_bytes(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                cameos,
                prop("ItemTooltips"),
                b"MTNK=x"
            )
            .unwrap(),
            Status::Refused
        );
    }

    #[test]
    fn player_copilot_cannot_capture_map_clicks_or_create_dismissable_nodes() {
        let (mut gui, mut tree) = (Gui::new(64), UiTree::new());
        tree.set_player(Some("test.wasm"));
        let capture = prop("CaptureMapClick");
        let dismissable = prop("Dismissable");

        // Player cannot set CaptureMapClick (neither on nor off).
        assert_eq!(
            tree.set(&mut gui, Source::Player, MapUi::Full, CURSOR, capture, 1)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.set(&mut gui, Source::Player, MapUi::Full, CURSOR, capture, 0)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.get(&gui, Source::Player, CURSOR, capture).unwrap(),
            (0, Status::Ok)
        );

        // CaptureMapClick getter is scoped per source so modules cannot observe each other.
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, CURSOR, capture, 1)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, capture).unwrap(),
            (1, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Map, CURSOR, capture).unwrap(),
            (0, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Player, CURSOR, capture).unwrap(),
            (0, Status::Ok)
        );
        assert_eq!(
            tree.set(&mut gui, Source::Map, MapUi::Overlay, CURSOR, capture, 1)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.get(&gui, Source::Map, CURSOR, capture).unwrap(),
            (1, Status::Ok)
        );
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, CURSOR, capture, 0)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, CURSOR, capture).unwrap(),
            (0, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Map, CURSOR, capture).unwrap(),
            (1, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Player, CURSOR, capture).unwrap(),
            (0, Status::Ok)
        );

        // Player cannot create a Dismissable node (and refused create cleans up its slot).
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Player,
                MapUi::Full,
                node_kind::TEXT,
                0,
                &[init("Dismissable", 1)],
            )
            .unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(tree.made.get(&super::super::SlotOrigin::Player).copied().unwrap_or(0), 0);
        assert_eq!(
            tree.create(
                &mut gui,
                Source::Player,
                MapUi::Full,
                node_kind::TEXT,
                0,
                &[init("Dismissable", 0)],
            )
            .unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(tree.made.get(&super::super::SlotOrigin::Player).copied().unwrap_or(0), 0);

        // Invalid init property for Player rolls back the created node and `made` count.
        assert!(
            tree.create(
                &mut gui,
                Source::Player,
                MapUi::Full,
                node_kind::TEXT,
                0,
                &[NodeInit { prop: -1, value: 0 }],
            )
            .is_err()
        );
        assert_eq!(tree.made.get(&super::super::SlotOrigin::Player).copied().unwrap_or(0), 0);
        assert!(gui.roots(Layer::Overlay).is_empty());
        assert!(tree.table.records.is_empty());

        // Player cannot set Dismissable on an existing node either.
        let (own, status) = tree
            .create(&mut gui, Source::Player, MapUi::Full, node_kind::TEXT, 0, &[])
            .unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(
            tree.set(&mut gui, Source::Player, MapUi::Full, own, dismissable, 1)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.get(&gui, Source::Player, own, dismissable).unwrap(),
            (0, Status::Ok)
        );
        assert!(!tree.key_escape(&gui));
    }

    #[test]
    fn player_copilot_find_read_and_tree_events_are_isolated_from_mod_map_engine() {
        let (mut gui, mut tree) = (Gui::new(256), UiTree::new());
        tree.set_player(Some("test.wasm"));

        // Engine chrome node.
        let chrome = gui.create(NodeKind::Dialog, None).unwrap();
        let engine_btn = gui.create(NodeKind::Button, Some(chrome)).unwrap();
        gui.set(engine_btn, Prop::Name, Value::Text("EngineBtn".into()))
            .unwrap();

        // Mod button (clickable + hoverable + dismissable) at (0,0)-(20,20).
        let (mod_btn, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::BUTTON,
                0,
                &[
                    init("X", 0),
                    init("Y", 0),
                    init("Width", 20),
                    init("Height", 20),
                    init("Hoverable", 1),
                    init("Dismissable", 1),
                ],
            )
            .unwrap();
        assert_eq!(
            tree.set_bytes(&mut gui, Source::Mod, MapUi::Overlay, mod_btn, prop("Name"), b"ModBtn")
                .unwrap(),
            Status::Ok
        );

        // Map button at (30,0)-(50,20).
        let (map_btn, _) = tree
            .create(
                &mut gui,
                Source::Map,
                MapUi::Overlay,
                node_kind::BUTTON,
                0,
                &[init("X", 30), init("Y", 0), init("Width", 20), init("Height", 20)],
            )
            .unwrap();
        assert_eq!(
            tree.set_bytes(&mut gui, Source::Map, MapUi::Overlay, map_btn, prop("Name"), b"MapBtn")
                .unwrap(),
            Status::Ok
        );

        // Player button (clickable + hoverable) at (60,0)-(80,20).
        let (player_btn, _) = tree
            .create(
                &mut gui,
                Source::Player,
                MapUi::Overlay,
                node_kind::BUTTON,
                0,
                &[
                    init("X", 60),
                    init("Y", 0),
                    init("Width", 20),
                    init("Height", 20),
                    init("Hoverable", 1),
                ],
            )
            .unwrap();
        assert_eq!(
            tree.set_bytes(
                &mut gui,
                Source::Player,
                MapUi::Overlay,
                player_btn,
                prop("Name"),
                b"PlayerBtn"
            )
            .unwrap(),
            Status::Ok
        );
        tree.layout(&mut gui, SCREEN, &Fixed);

        // find isolation: Player sees only its own node; Mod/Map see Engine/Mod/Map, never Player.
        assert_eq!(tree.find(&gui, Source::Player, "PlayerBtn"), (player_btn, Status::Ok));
        assert_eq!(tree.find(&gui, Source::Player, "EngineBtn"), (0, Status::NotFound));
        assert_eq!(tree.find(&gui, Source::Player, "ModBtn"), (0, Status::NotFound));
        assert_eq!(tree.find(&gui, Source::Player, "MapBtn"), (0, Status::NotFound));
        assert_eq!(tree.find(&gui, Source::Mod, "PlayerBtn"), (0, Status::NotFound));
        assert_eq!(tree.find(&gui, Source::Map, "PlayerBtn"), (0, Status::NotFound));
        assert_eq!(tree.find(&gui, Source::Mod, "MapBtn"), (map_btn, Status::Ok));
        assert_eq!(tree.find(&gui, Source::Map, "ModBtn"), (mod_btn, Status::Ok));
        assert_eq!(tree.find(&gui, Source::Mod, "EngineBtn").1, Status::Ok);
        assert_eq!(tree.find(&gui, Source::Map, "EngineBtn").1, Status::Ok);

        // get isolation: Player cannot read Mod/Map nodes by guessed handle; Mod/Map cannot read Player.
        let visible = prop("Visible");
        assert_eq!(
            tree.get(&gui, Source::Player, mod_btn, visible).unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(
            tree.get(&gui, Source::Player, map_btn, visible).unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, player_btn, visible).unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(
            tree.get(&gui, Source::Map, player_btn, visible).unwrap(),
            (0, Status::Refused)
        );
        assert_eq!(
            tree.get(&gui, Source::Player, player_btn, visible).unwrap(),
            (1, Status::Ok)
        );

        // Hover across Mod -> Player: each side receives only its own node's Hover events.
        tree.pointer_move(&gui, 5, 5, None);
        tree.pointer_move(&gui, 65, 5, None);
        tree.pointer_move(&gui, 200, 200, None);
        let hovered = tree.take_events();
        let kinds_refs = |list: &[ClientEvent]| -> Vec<(i32, i64, i32)> {
            list.iter().map(|e| (e.kind, e.reference, e.value)).collect()
        };
        assert_eq!(
            kinds_refs(&hovered[Source::Mod as usize]),
            [
                (client_event::HOVER, mod_btn, 1),
                (client_event::HOVER, mod_btn, 0),
            ]
        );
        assert_eq!(
            kinds_refs(&hovered[Source::Map as usize]),
            [
                (client_event::HOVER, mod_btn, 1),
                (client_event::HOVER, mod_btn, 0),
            ]
        );
        assert_eq!(
            kinds_refs(&hovered[Source::Player as usize]),
            [
                (client_event::HOVER, player_btn, 1),
                (client_event::HOVER, player_btn, 0),
            ]
        );

        // Esc dismisses Mod's Dismissable node -> Mod/Map receive Dismiss, Player does not.
        assert!(tree.key_escape(&gui));
        let dismissed = tree.take_events();
        assert_eq!(
            kinds_refs(&dismissed[Source::Mod as usize]),
            [(client_event::DISMISS, mod_btn, -1)]
        );
        assert_eq!(
            kinds_refs(&dismissed[Source::Map as usize]),
            [(client_event::DISMISS, mod_btn, -1)]
        );
        assert!(dismissed[Source::Player as usize].is_empty());

        // Turn off Dismissable on mod_btn so clicks reach buttons/map cleanly.
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, mod_btn, prop("Dismissable"), 0)
                .unwrap(),
            Status::Ok
        );

        // Click on Mod button -> Mod/Map see Click, Player does not.
        assert!(tree.pointer_down(&mut gui, 5, 5, 0, Some((1, 1))));
        let clicked_mod = tree.take_events();
        assert_eq!(
            kinds_refs(&clicked_mod[Source::Mod as usize]),
            [(client_event::CLICK, mod_btn, -1)]
        );
        assert_eq!(
            kinds_refs(&clicked_mod[Source::Map as usize]),
            [(client_event::CLICK, mod_btn, -1)]
        );
        assert!(clicked_mod[Source::Player as usize].is_empty());

        // Click on Player button -> Player sees Click, Mod/Map do not.
        assert!(tree.pointer_down(&mut gui, 65, 5, 0, Some((2, 2))));
        let clicked_player = tree.take_events();
        assert!(clicked_player[Source::Mod as usize].is_empty());
        assert!(clicked_player[Source::Map as usize].is_empty());
        assert_eq!(
            kinds_refs(&clicked_player[Source::Player as usize]),
            [(client_event::CLICK, player_btn, -1)]
        );

        // Uncaptured map click reaches Mod, Map, and Player.
        assert!(!tree.pointer_down(&mut gui, 200, 200, 0, Some((9, 10))));
        let uncaptured = tree.take_events();
        for source in Source::ALL {
            assert_eq!(
                kinds_refs(&uncaptured[source as usize]),
                [(client_event::MAP_CLICK, cell_ref((9, 10)), 0)]
            );
        }

        // Mod-captured map click reaches Mod/Map, not Player.
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, CURSOR, prop("CaptureMapClick"), 1)
                .unwrap(),
            Status::Ok
        );
        // A unit control obscures the cell here. Even with capture enabled,
        // the module must leave that press to the control.
        tree.pointer_move(&gui, 200, 200, None);
        assert_eq!(tree.cursor.cell, None);
        let _ = tree.take_events();
        assert!(!tree.pointer_down(&mut gui, 200, 200, 0, None));
        assert!(tree.take_events().iter().all(|events| events.is_empty()));
        assert!(tree.pointer_down(&mut gui, 200, 200, 0, Some((11, 12))));
        let captured = tree.take_events();
        assert_eq!(
            kinds_refs(&captured[Source::Mod as usize]),
            [(client_event::MAP_CLICK, cell_ref((11, 12)), 0)]
        );
        assert_eq!(
            kinds_refs(&captured[Source::Map as usize]),
            [(client_event::MAP_CLICK, cell_ref((11, 12)), 0)]
        );
        assert!(captured[Source::Player as usize].is_empty());
    }
}
