// SPDX-License-Identifier: GPL-3.0-only
//! Optional spatial server presentation receiver. This is not a Simulation:
//! it cannot tick, spawn native actors or authorize a gameplay operation.
//! The desktop transport owns it until a whole validated picture is published.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::sim::production::{BuildQueueState, ProductionCategory};

pub const MAX_ROWS: usize = 4096;
pub const MAX_REPLY_BYTES: usize = 8 * 1024 * 1024;
const MAX_WIRE_COUNTER: u64 = 9_007_199_254_740_991;
const SCHEMA: &str = "vera20k.spatial.view.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ActorId(pub u64);

impl TryFrom<String> for ActorId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let id = text.parse::<u64>().map_err(|_| "invalid actor identity")?;
        if id.to_string() != text {
            return Err("noncanonical actor identity");
        }
        Ok(Self(id))
    }
}

impl From<ActorId> for String {
    fn from(id: ActorId) -> Self {
        id.0.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    /// A 64x64 bounded native-coordinate preview, clamped at map edges.
    pub fn centered(x: u16, y: u16, width: u16, height: u16) -> Self {
        let w = width.min(64);
        let h = height.min(64);
        Self { x: x.saturating_sub(w / 2).min(width - w),
            y: y.saturating_sub(h / 2).min(height - h), width: w, height: h }
    }

    pub fn valid(self, width: u16, height: u16) -> bool {
        self.width > 0
            && self.height > 0
            && usize::from(self.width) * usize::from(self.height) <= MAX_ROWS
            && self.x.checked_add(self.width).is_some_and(|end| end <= width)
            && self.y.checked_add(self.height).is_some_and(|end| end <= height)
    }

    fn contains(self, (x, y): (u16, u16)) -> bool {
        x.checked_sub(self.x).is_some_and(|dx| dx < self.width)
            && y.checked_sub(self.y).is_some_and(|dy| dy < self.height)
    }
}

/// These values must come from the client's locally loaded map and rules,
/// not from the first network response. This handshake does not cover art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedWorld {
    pub map_source_sha256: String,
    pub rules_hash: String,
    pub width: u16,
    pub height: u16,
}

impl ExpectedWorld {
    pub fn valid(&self) -> bool {
        self.width > 0 && self.height > 0
            && hex(&self.map_source_sha256, 64) && hex(&self.rules_hash, 16)
    }
}

fn hex(text: &str, size: usize) -> bool {
    text.len() == size && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Actor {
    pub id: ActorId,
    pub owner_key: String,
    pub owner: String,
    pub owned: bool,
    pub type_name: String,
    pub category: EntityCategory,
    pub x: u16,
    pub y: u16,
    pub world: [i32; 3],
    pub level: u8,
    pub facing: u16,
    pub health: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Overlay {
    pub kind: Option<u16>,
    pub data: u8,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Cell {
    pub x: u16,
    pub y: u16,
    pub revealed: bool,
    pub visible: bool,
    pub level: Option<u8>,
    pub land_type: Option<u8>,
    pub overlay: Option<Overlay>,
}

/// A local presentation request key. Geometry comes only from the matching
/// content handshake; the server supplies the actual placement decisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverKey {
    pub type_name: String,
    pub product: ActorId,
    pub origin: (u16, u16),
    pub dimensions: (u16, u16),
    pub cells: Vec<(u16, u16)>,
    pub revision: u64,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverRequest {
    pub key: HoverKey,
    pub generation: u64,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HoverReply {
    PlacementHeld {
        tick: u64, product: ActorId, type_name: String, x: u16, y: u16,
        preview: Option<WireFoundation>,
    },
    Error { message: String, fatal: bool },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WireFoundation {
    width: u16, height: u16,
    valid: bool, in_build_area: bool, foundation_visible: bool,
    reason: Option<String>,
    cells: Vec<WireFoundationCell>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireFoundationCell {
    x: u16, y: u16, level: i8, slope: u8, valid: bool,
}

impl HoverKey {
    pub(super) fn validate_reply(
        &self, reply: HoverReply, map: (u16, u16),
    ) -> Result<Option<crate::sim::production::BuildingPlacementPreview>, &'static str> {
        use crate::sim::production::{BuildingPlacementCell, BuildingPlacementError, BuildingPlacementPreview};
        let (tick, product, type_name, x, y, preview) = match reply {
            HoverReply::PlacementHeld { tick, product, type_name, x, y, preview } =>
                (tick, product, type_name, x, y, preview),
            HoverReply::Error { message, fatal } => {
                let _ = message;
                return if fatal { Err("fatal held preview reply") } else { Ok(None) };
            }
        };
        if product != self.product || product.0 == 0 || type_name != self.type_name
            || (x,y) != self.origin || tick < self.tick || tick > MAX_WIRE_COUNTER
        { return Err("held preview identity or tick mismatch"); }
        let Some(preview) = preview else { return Ok(None); };
        if (preview.width, preview.height) != self.dimensions
            || !preview.foundation_visible || preview.cells.is_empty() || preview.cells.len() > 256
            || usize::from(preview.width) * usize::from(preview.height) > 256
            || x.checked_add(preview.width).is_none_or(|end| end > map.0)
            || y.checked_add(preview.height).is_none_or(|end| end > map.1)
            || (preview.valid && !preview.in_build_area)
        { return Err("invalid held preview geometry or gates"); }
        let mut seen = BTreeSet::new();
        for cell in &preview.cells {
            if cell.x >= map.0 || cell.y >= map.1 || !seen.insert((cell.x, cell.y)) {
                return Err("invalid or duplicate foundation cell");
            }
        }
        if seen.iter().copied().collect::<Vec<_>>() != self.cells {
            return Err("held preview foundation shape mismatch");
        }
        let reason = match preview.reason.as_deref() {
            None => None,
            Some("Not ready for placement") => Some(BuildingPlacementError::NotReady),
            Some("Not a building") => Some(BuildingPlacementError::NotBuilding),
            Some("Blocked terrain") => Some(BuildingPlacementError::BlockedTerrain),
            Some("Overlaps structure") => Some(BuildingPlacementError::OverlapsStructure),
            Some("Outside build radius") => Some(BuildingPlacementError::OutOfBuildArea),
            _ => return Err("unknown native placement reason"),
        };
        Ok(Some(BuildingPlacementPreview {
            rx: x, ry: y, width: preview.width, height: preview.height,
            valid: preview.valid, in_build_area: preview.in_build_area,
            foundation_visible: preview.foundation_visible, reason,
            cells: preview.cells.into_iter().map(|cell| BuildingPlacementCell {
                coord: (cell.x,cell.y), level: cell.level, slope: cell.slope, valid: cell.valid,
            }).collect(),
            wall_autofill_cells: Vec::new(),
        }))
    }
}

/// Main-thread, latest-desired mailbox. One attempt per verified view
/// revision, never a FIFO of cursor events. A-B-A still changes generation.
#[derive(Default)]
pub(super) struct HoverState {
    desired: Option<HoverKey>,
    generation: u64,
    attempted_revision: Option<u64>,
    preview: Option<crate::sim::production::BuildingPlacementPreview>,
}

impl HoverState {
    pub(super) fn desire(&mut self, desired: Option<HoverKey>) {
        if self.desired != desired {
            self.desired = desired;
            self.generation = self.generation.wrapping_add(1);
            self.preview = None;
        }
    }

    pub(super) fn preview(&self) -> Option<crate::sim::production::BuildingPlacementPreview> {
        self.preview.clone()
    }

    pub(super) fn next(&mut self) -> Option<HoverRequest> {
        let key = self.desired.as_ref()?;
        if self.attempted_revision == Some(key.revision) { return None; }
        self.attempted_revision = Some(key.revision);
        Some(HoverRequest { key: key.clone(), generation: self.generation })
    }

    pub(super) fn complete(
        &mut self, request: HoverRequest,
        preview: Option<crate::sim::production::BuildingPlacementPreview>,
    ) -> bool {
        if self.desired.as_ref() != Some(&request.key) || self.generation != request.generation {
            return false;
        }
        self.preview = preview;
        true
    }

    pub(super) fn invalidate(&mut self) -> bool {
        let changed = self.preview.is_some();
        self.desire(None);
        changed
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct House {
    pub name: String,
    pub credits: i32,
    pub spent_credits: i32,
    pub power_output: i32,
    pub power_drain: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Factory {
    pub category: ProductionCategory,
    pub type_name: String,
    pub progress: u16,
    pub state: BuildQueueState,
    pub queue: Vec<String>,
    #[serde(default)]
    pub ready_product_id: Option<ActorId>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BuildOption {
    pub type_name: String,
    pub category: ProductionCategory,
    pub cost: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Header {
    pub revision: u64,
    pub baseline: Option<u64>,
    pub tick: u64,
    pub binary_frame: u32,
    pub rect: Rect,
    pub house: House,
    pub factories: Vec<Factory>,
    pub build_options: Vec<BuildOption>,
}

impl Header {
    /// Stock-house production projection. Type names are wire identities,
    /// not local interned indices. Keep ambiguous name-only commands closed.
    pub fn build_order(&self, name: &str, category: ProductionCategory) -> Result<Order, &'static str> {
        let mut matching = self.build_options.iter()
            .filter(|option| option.type_name.eq_ignore_ascii_case(name));
        let option = matching.next().ok_or("type not in authoritative build options")?;
        if matching.next().is_some() || option.category != category {
            return Err("ambiguous spatial production identity");
        }
        // First slice: one fresh build per idle stock slot. Never interpret a
        // repeated click as resume, cancel, place or a second production order.
        if self.factories.iter().any(|f| f.category == category) {
            return Err("spatial factory already holds a product");
        }
        Ok(Order::Build { type_name: option.type_name.clone() })
    }

    /// Presentation identity only. No authority to place, and no synthetic
    /// local actor. Older views lacking a held ID cannot arm remote placement.
    pub fn ready_building_product(
        &self, name: &str, category: ProductionCategory,
    ) -> Option<ActorId> {
        if !matches!(category, ProductionCategory::Building | ProductionCategory::Defense) {
            return None;
        }
        self.factories.iter().find(|f| f.category == category
            && f.type_name.eq_ignore_ascii_case(name)
            && f.state == BuildQueueState::Done && f.progress == 54)
            .and_then(|f| f.ready_product_id)
    }

    pub fn same_production(&self, other: &Self) -> bool {
        self.house == other.house && self.factories == other.factories
            && self.build_options == other.build_options
    }

    fn valid_production(&self) -> bool {
        let name = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        let mut slots = BTreeSet::new();
        let mut options = BTreeSet::new();
        let mut products = BTreeSet::new();
        self.factories.len() <= 6 && self.build_options.len() <= MAX_ROWS
            && self.factories.iter().all(|f| slots.insert(f.category)
                && name(&f.type_name) && f.progress <= 54 && f.queue.len() <= MAX_ROWS
                && f.queue.iter().all(|n| name(n))
                && f.ready_product_id.is_none_or(|id| id.0 != 0
                    && products.insert(id)
                    && matches!(f.category, ProductionCategory::Building | ProductionCategory::Defense)
                    && f.state == BuildQueueState::Done && f.progress == 54))
            && self.build_options.iter().all(|o| name(&o.type_name) && o.cost >= 0
                && options.insert((o.category, o.type_name.to_ascii_lowercase())))
    }
}

#[derive(Debug, Deserialize)]
struct Changes<T, K> {
    upsert: Vec<T>,
    remove: Vec<K>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct TraceOutcome {
    pub session_id: String,
    pub trace_id: String,
    pub evidence_mode: String,
    pub actor_id: ActorId,
    pub client_order_id: String,
    pub native_ticket: String,
    pub result_actor_id: ActorId,
    pub receiver_tick: String,
    pub commit_tick: String,
    pub admission_tick: String,
    pub sequence: String,
}

fn canonical_counter(s: &str) -> Option<u64> {
    let n: u64 = s.parse().ok()?;
    (n.to_string() == s && n <= MAX_WIRE_COUNTER).then_some(n)
}

impl TraceOutcome {
    fn valid_at(&self, tick: u64) -> bool {
        let key = |s: &str| !s.is_empty() && s.len() <= 128 &&
            s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b));
        let (Some(admission), Some(receiver), Some(commit), Some(sequence)) = (
            canonical_counter(&self.admission_tick), canonical_counter(&self.receiver_tick),
            canonical_counter(&self.commit_tick), canonical_counter(&self.sequence),
        ) else { return false; };
        let Some(ticket) = self.native_ticket.strip_prefix('n').and_then(|s| s.parse::<u64>().ok()) else {
            return false;
        };
        key(&self.session_id) && key(&self.trace_id)
            && matches!(self.evidence_mode.as_str(), "native_gui" | "fixture" | "protocol")
            && self.actor_id.0 != 0 && self.result_actor_id.0 != 0 && self.actor_id != self.result_actor_id
            && ticket != 0 && format!("n{ticket}") == self.native_ticket
            && self.client_order_id.parse::<u64>().is_ok_and(|id| id != 0 && id.to_string() == self.client_order_id)
            && sequence != 0 && admission <= receiver && receiver <= commit && commit <= tick
    }
}

fn validated_trace_outcomes(raw: serde_json::Value, tick: u64) -> Vec<TraceOutcome> {
    // Malformed optional diagnostics cannot authorize or invalidate a gameplay view.
    if !raw.as_array().is_some_and(|rows| rows.len() <= 32) { return Vec::new(); }
    let Ok(rows) = serde_json::from_value::<Vec<TraceOutcome>>(raw) else { return Vec::new(); };
    let mut tickets = BTreeSet::new();
    let mut traces = BTreeSet::new();
    if rows.iter().any(|row| !row.valid_at(tick)
        || !tickets.insert(row.native_ticket.as_str())
        || !traces.insert((row.session_id.as_str(), row.trace_id.as_str())))
    {
        return Vec::new();
    }
    rows
}

#[derive(Debug, Deserialize)]
pub struct Patch {
    schema: String,
    map_source_sha256: String,
    rules_hash: String,
    map_width: u16,
    map_height: u16,
    #[serde(flatten)]
    header: Header,
    actors: Changes<Actor, ActorId>,
    cells: Changes<Cell, String>,
    #[serde(default)]
    trace_outcomes: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Replica {
    header: Option<Header>,
    actors: BTreeMap<ActorId, Actor>,
    cells: BTreeMap<(u16, u16), Cell>,
    trace_outcomes: Vec<TraceOutcome>,
}

impl Replica {
    pub fn header(&self) -> Option<&Header> { self.header.as_ref() }
    pub fn actors(&self) -> &BTreeMap<ActorId, Actor> { &self.actors }
    pub fn cells(&self) -> &BTreeMap<(u16, u16), Cell> { &self.cells }
    pub fn baseline(&self) -> Option<u64> { self.header.as_ref().map(|h| h.revision) }
    pub(super) fn trace_outcomes(&self) -> &[TraceOutcome] { &self.trace_outcomes }

    /// Validate the complete patch before touching any published row. A bad
    /// packet never advances the acknowledged revision, nor partially changes
    /// the picture. A removal only means a row left this interest rectangle.
    pub fn apply(&mut self, expected: &ExpectedWorld, requested: Rect, patch: Patch) -> Result<(), &'static str> {
        let Patch { schema, map_source_sha256, rules_hash, map_width, map_height, header, actors, cells, trace_outcomes } = patch;
        if schema != SCHEMA || !expected.valid()
            || !map_source_sha256.eq_ignore_ascii_case(&expected.map_source_sha256)
            || !rules_hash.eq_ignore_ascii_case(&expected.rules_hash)
            || (map_width, map_height) != (expected.width, expected.height)
            || header.rect != requested || !requested.valid(map_width, map_height)
        {
            return Err("view content or interest mismatch");
        }
        if header.revision == 0 || header.revision > MAX_WIRE_COUNTER || header.tick > MAX_WIRE_COUNTER
            || self.header.as_ref().is_some_and(|old| header.revision <= old.revision || header.tick < old.tick)
        {
            return Err("view revision or tick regressed");
        }
        if !header.valid_production() {
            return Err("invalid spatial production projection");
        }
        let reset = header.baseline.is_none();
        if !reset && !self.header.as_ref().is_some_and(|old| Some(old.revision) == header.baseline && old.rect == requested) {
            return Err("view baseline mismatch");
        }
        let actor_keys = actors.upsert.iter().map(|a| a.id);
        if actors.upsert.iter().any(|a| !requested.contains((a.x, a.y)) || a.type_name.is_empty()) {
            return Err("invalid actor row");
        }
        if cells.upsert.iter().any(|c| !requested.contains((c.x, c.y))) {
            return Err("invalid cell row");
        }
        let cell_removals = cells.remove.iter().map(|key| parse_cell(key)).collect::<Result<Vec<_>, _>>()?;
        if cell_removals.iter().any(|&key| !requested.contains(key)) {
            return Err("invalid cell removal");
        }
        validate_changes(&self.actors, reset, actor_keys, &actors.remove, MAX_ROWS)?;
        validate_changes(&self.cells, reset, cells.upsert.iter().map(|c| (c.x, c.y)), &cell_removals,
            usize::from(requested.width) * usize::from(requested.height))?;
        for id in header.factories.iter().filter_map(|f| f.ready_product_id) {
            if actors.upsert.iter().any(|a| a.id == id)
                || (!reset && self.actors.contains_key(&id) && !actors.remove.contains(&id))
            {
                return Err("ready product also present as map actor");
            }
        }
        // From here all operations are infallible (except allocation failure).
        if reset { self.actors.clear(); self.cells.clear(); }
        for id in actors.remove { self.actors.remove(&id); }
        for row in actors.upsert { self.actors.insert(row.id, row); }
        for key in cell_removals { self.cells.remove(&key); }
        for row in cells.upsert { self.cells.insert((row.x, row.y), row); }
        self.trace_outcomes = validated_trace_outcomes(trace_outcomes, header.tick);
        self.header = Some(header);
        Ok(())
    }
}

fn parse_cell(text: &str) -> Result<(u16, u16), &'static str> {
    let (x, y) = text.split_once(',').ok_or("invalid cell identity")?;
    let x = x.parse::<u16>().map_err(|_| "invalid cell x")?;
    let y = y.parse::<u16>().map_err(|_| "invalid cell y")?;
    if format!("{x},{y}") != text { return Err("noncanonical cell identity"); }
    Ok((x, y))
}

fn validate_changes<K: Copy + Ord, V>(old: &BTreeMap<K, V>, reset: bool,
    upserts: impl Iterator<Item = K>, removals: &[K], limit: usize) -> Result<(), &'static str> {
    if removals.len() > limit || (reset && !removals.is_empty()) { return Err("invalid removal budget"); }
    let mut touched = BTreeSet::new();
    let mut count = if reset { 0 } else { old.len() };
    for key in removals {
        if !old.contains_key(key) || !touched.insert(*key) { return Err("unknown or duplicate removal"); }
        count -= 1;
    }
    let mut upsert_count = 0;
    for key in upserts {
        upsert_count += 1;
        if upsert_count > limit || !touched.insert(key) { return Err("duplicate row or row budget exceeded"); }
        if reset || !old.contains_key(&key) { count += 1; }
    }
    if count > limit { return Err("replica row budget exceeded"); }
    Ok(())
}

/// The first player-visible command chain. Serialize IDs as decimal strings;
/// the authoritative native backend, not this projection, admits orders.
#[derive(Debug, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Order {
    Deploy { unit: ActorId },
    Move { unit: ActorId, x: u16, y: u16 },
    Attack { unit: ActorId, target: ActorId },
    Stop { unit: ActorId },
    Build { type_name: String },
    Place { type_name: String, x: u16, y: u16 },
    PlaceHeld { type_name: String, product: ActorId, x: u16, y: u16 },
    PlaceMobile { category: ProductionCategory },
}

/// Translate only commands with an exact native CLI counterpart. The caller
/// resolves local interned type IDs to names; never transmit interned indexes.
/// Selection is presentation-local, not an authority command. Unsupported
/// commands must not fall through to the local simulation in attach mode.
pub fn order_from_command(
    command: &crate::sim::command::Command,
    type_name: impl Fn(crate::sim::intern::InternedId) -> Option<String>,
) -> Result<Order, &'static str> {
    use crate::sim::command::Command;
    let name = |id| type_name(id).filter(|name| !name.is_empty()).ok_or("unknown local type identity");
    match command {
        Command::DeployMcv { entity_id } => Ok(Order::Deploy { unit: ActorId(*entity_id) }),
        Command::Move { entity_id, target_rx, target_ry } => Ok(Order::Move { unit: ActorId(*entity_id), x: *target_rx, y: *target_ry }),
        Command::Attack { attacker_id, target_id } => Ok(Order::Attack { unit: ActorId(*attacker_id), target: ActorId(*target_id) }),
        Command::Stop { entity_id } => Ok(Order::Stop { unit: ActorId(*entity_id) }),
        Command::QueueProduction { type_id } => Ok(Order::Build { type_name: name(*type_id)? }),
        Command::PlaceReadyBuilding { type_id, rx, ry } => Ok(Order::Place { type_name: name(*type_id)?, x: *rx, y: *ry }),
        Command::PlaceProducedMobile { category } => Ok(Order::PlaceMobile { category: *category }),
        _ => Err("command not supported by spatial attachment"),
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum OrderReply {
    /// Native admission only, NOT execution or proof of a gameplay result.
    Queued { tick: u64, sequence: u64 },
    Error { message: String, fatal: bool },
}

#[cfg(all(test, tests_app_match))]
#[path = "spatial_replica_tests.rs"]
mod tests;
