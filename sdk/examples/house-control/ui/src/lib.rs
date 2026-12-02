//! `ui.wasm` of the house-control demo (RFC 0001 0.3.0).
//!
//! - A control panel: five toggles, each a one-byte message to the mod's
//!   `rules.wasm`; their labels follow the simulation's `HouseControl.State`
//!   and `HouseControl.FastWorld` variables.
//! - A small custom sidebar: the first types this player can build
//!   (`find` over types with `Buildable=1`), each with its queued copies
//!   (`ProductionQueued`). A click queues one through `client_send_order`,
//!   which a click lets through as the player's own input without the
//!   room's automation switch. A bar shows the building factory's progress.
//! - A "place" button that enters the game's own placement of the ready
//!   building (`BeginPlacement`); `PlacementEnded` reports how it ended.
#![no_std]

use vera20k_sdk::client;
use vera20k_sdk::client::prelude::*;
use vera20k_sdk::{Find, Op, Order};

/// The toggles, in message order (message `i + 1`): label, state bit (0
/// for the world's BuildSpeed, read from `HouseControl.FastWorld`).
const TOGGLES: [(&str, i64); 5] = [
    ("瞬间建造", 1),
    ("科技全开", 2),
    ("建造加速 x4", 4),
    ("全局 BuildSpeed=0.05", 0),
    ("本方解锁基洛夫", 8),
];
const ENTRIES: usize = 6;
/// Render frames between two refreshes of the buildable list.
const REFRESH: u32 = 15;

static PANEL: [NodeSlot; 5] = [const { NodeSlot::new() }; 5];
static ENTRY: [NodeSlot; ENTRIES] = [const { NodeSlot::new() }; ENTRIES];
static PLACE: NodeSlot = NodeSlot::new();
static PROGRESS: NodeSlot = NodeSlot::new();
static INFO: NodeSlot = NodeSlot::new();

static STATE: ClientVar = ClientVar::new("HouseControl.State");
static FAST_WORLD: ClientVar = ClientVar::new("HouseControl.FastWorld");

/// The types the sidebar entries show, as type references (0: none).
static mut TYPES: [i64; ENTRIES] = [0; ENTRIES];
static mut FRAMES: u32 = 0;

/// A line of label text in a fixed buffer.
struct Line {
    buf: [u8; 96],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            buf: [0; 96],
            len: 0,
        }
    }

    fn push(&mut self, text: &str) -> &mut Self {
        let room = self.buf.len() - self.len;
        // Cut at a character boundary.
        let mut take = text.len().min(room);
        while !text.is_char_boundary(take) {
            take -= 1;
        }
        self.buf[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        self
    }

    fn number(&mut self, mut value: i64) -> &mut Self {
        if value < 0 {
            self.push("-");
            value = -value;
        }
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        // ASCII digits are UTF-8.
        let text = core::str::from_utf8(&digits[at..]).unwrap_or("");
        self.push(text)
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

fn button(x: i32, y: i32, width: i32) -> Option<Node> {
    let node = Ui::create_with(
        NodeKind::Button,
        Node(NO_HANDLE),
        &[
            (Prop::X, i64::from(x)),
            (Prop::Y, i64::from(y)),
            (Prop::Width, i64::from(width)),
            (Prop::Height, 22),
        ],
    )
    .ok()?;
    let _ = node.set_clickable(true);
    Some(node)
}

fn start() {
    for (i, slot) in PANEL.iter().enumerate() {
        if let Some(node) = button(16, 96 + 26 * i as i32, 220) {
            slot.set(node);
        }
    }
    if let Ok(info) = Ui::create_with(
        NodeKind::Text,
        Node(NO_HANDLE),
        &[
            (Prop::X, 16),
            (Prop::Y, 240),
            (Prop::Width, 220),
            (Prop::Height, 20),
        ],
    ) {
        INFO.set(info);
    }
    if let Ok(bar) = Ui::create_with(
        NodeKind::Bar,
        Node(NO_HANDLE),
        &[
            (Prop::X, 16),
            (Prop::Y, 262),
            (Prop::Width, 220),
            (Prop::Height, 8),
        ],
    ) {
        PROGRESS.set(bar);
    }
    for (i, slot) in ENTRY.iter().enumerate() {
        if let Some(node) = button(16, 276 + 26 * i as i32, 220) {
            slot.set(node);
        }
    }
    if let Some(node) = button(16, 276 + 26 * ENTRIES as i32, 220) {
        let _ = node.set_label("放置建筑");
        PLACE.set(node);
    }
}

/// The buildable types this player sees, first [`ENTRIES`] of them.
fn refresh_types(me: House) {
    let mut query = Find::types(TypeRef::any(NameKind::TechnoType))
        .seen_by(me)
        .where_prop(Prop::Buildable, Op::Eq, 1);
    let mut found = [0i64; ENTRIES];
    let count = client::find_page(&mut query, &mut found, 0).map_or(0, |(count, _)| count);
    // SAFETY: one thread.
    unsafe {
        TYPES = [0; ENTRIES];
        TYPES[..count].copy_from_slice(&found[..count]);
    }
}

fn types() -> [i64; ENTRIES] {
    // SAFETY: one thread.
    unsafe { TYPES }
}

fn render(_dt: f32, _alpha: f32) {
    let me = Client::viewer();
    let show = !me.is_none();
    for slot in PANEL.iter().chain(&ENTRY).chain([&PLACE, &PROGRESS, &INFO]) {
        let node = slot.get();
        if !node.is_none() {
            let _ = node.set_visible(show);
        }
    }
    if !show {
        return;
    }
    let state = STATE.get_house(me).unwrap_or(0);
    let fast = FAST_WORLD.get().unwrap_or(0) != 0;
    for (slot, (label, bit)) in PANEL.iter().zip(TOGGLES) {
        let on = if bit == 0 { fast } else { state & bit != 0 };
        let mut line = Line::new();
        line.push(label).push(if on { ": 开" } else { ": 关" });
        let _ = slot.get().set_label(line.as_str());
    }

    // SAFETY: one thread.
    let frames = unsafe {
        FRAMES = FRAMES.wrapping_add(1);
        FRAMES
    };
    if frames % REFRESH == 1 {
        refresh_types(me);
    }
    let mut name = [0u8; 64];
    for (slot, kind) in ENTRY.iter().zip(types()) {
        let node = slot.get();
        if kind == 0 {
            let _ = node.set_visible(false);
            continue;
        }
        let mut line = Line::new();
        let text = client::get(TypeRef(kind), Prop::Name)
            .and_then(|id| client::name_of(NameKind::String, id as i32, &mut name));
        line.push(text.unwrap_or("?"));
        let queued = client::get(TypeRef(kind), Prop::ProductionQueued).unwrap_or(0);
        if queued > 0 {
            line.push(" x").number(queued);
        }
        let _ = node.set_label(line.as_str());
    }

    let progress = client::get(me, Prop::Factory_Building_Progress).unwrap_or(0);
    let _ = PROGRESS.get().set_fill(progress as i32);
    let mut line = Line::new();
    line.push("建筑 ")
        .number(progress)
        .push("% 步兵 ")
        .number(client::get(me, Prop::Factory_Infantry_Progress).unwrap_or(0))
        .push("% 车辆 ")
        .number(client::get(me, Prop::Factory_Vehicle_Progress).unwrap_or(0))
        .push("%");
    let _ = INFO.get().set_label(line.as_str());
    let _ = PLACE.get().set_enabled(ready_building(me).is_some());
}

/// The ready building of the Building, else the Defense factory.
fn ready_building(me: House) -> Option<TypeRef> {
    [
        (Prop::Factory_Building_Ready, Prop::Factory_Building_Type),
        (Prop::Factory_Defense_Ready, Prop::Factory_Defense_Type),
    ]
    .into_iter()
    .find(|&(ready, _)| client::get(me, ready) == Ok(1))
    .and_then(|(_, kind)| client::get(me, kind).ok())
    .map(TypeRef)
}

fn on_click(event: &ClientEventRecord) {
    let node = event.node();
    if let Some(op) = PANEL.iter().position(|slot| slot.get() == node) {
        if Client::send_message(&[op as u8 + 1]).is_err() {
            client::log("house-control: the message was refused");
        }
        return;
    }
    if let Some(i) = ENTRY.iter().position(|slot| slot.get() == node) {
        let kind = types()[i];
        // A click is the player's input: no automation switch needed.
        if kind != 0 && Client::order(&Order::queue_production(TypeRef(kind))).is_err() {
            client::log("house-control: the build was refused");
        }
        return;
    }
    if node == PLACE.get()
        && let Some(kind) = ready_building(Client::viewer())
        && Local::begin_placement(kind).is_err()
    {
        client::log("house-control: no building to place");
    }
}

fn on_placement_ended(event: &ClientEventRecord) {
    let text = if event.value == 1 {
        "已放置"
    } else {
        "已取消放置"
    };
    let _ = Local::show_message(text, 0);
}

vera20k_sdk::on_start!(start);
vera20k_sdk::on_render!(render);
vera20k_sdk::on_client_event!(
    ClientEvent::Click => on_click,
    ClientEvent::PlacementEnded => on_placement_ended,
);
