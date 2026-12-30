//! Real-client-module Copilot integration on a retail headless scenario.
//!
//! `vera20k-headless` cannot depend on the client crate's `app::ui_modules`,
//! so this module carries a narrow test-support `ClientHost` that mirrors the
//! Host's `FrameHost` and `local.rs` routing: reads go through the real
//! simulation `client_reads` visibility gate, actions register hotkeys and
//! show messages, `client_send_order` goes through `check_client_order`, the
//! Host's own command encoders and `issue_local_command`, and simulation
//! client outbox events are forwarded with the Host's CLIENT_MODULE tagging.

use std::collections::{BTreeMap, HashMap, VecDeque};

use vera20k_wasm_ext::client::{
    self, CLIENT_CAMERA, CLIENT_CURSOR, CLIENT_FRAME_BUDGET, CLIENT_SETTINGS, ClientEvent,
    REF_KIND_CLIENT_GLOBAL, client_event,
};
use vera20k_wasm_ext::command_issuer;
use vera20k_wasm_ext::triggers::{EVENT_COMMANDED, EVENT_ORDER_REFUSED, EventRecord};
use vera20k_wasm_ext::{
    ActionParams, ClientHost, ClientModule, FindPage, Invalid, Limits, NAME_HOTKEY, NAME_NOTIFY,
    NodeInit, Order, Query, Source, Status,
};

use super::client_reads::{self, ClientView, LocalFacts, Viewer};
use super::orders::{CommandRequest, check_client_order, command_request};
use super::tests::{prop, session_with_computer};
use super::house_ref;
use crate::headless_scenario::HeadlessScenario;
use crate::sim::command::{Command, CommandEnvelope, ProductionEvent};
use crate::sim::intern::InternedId;

const MAP: &str = "XMP03T4.MAP";
const SEED: u32 = 0x1269;
const REF_KIND_SHIFT: u32 = 48;
const RECORD_KIND: usize = 4;
const RECORD_SUBJECT: usize = 24;
const RECORD_OTHER: usize = 32;
const RECORD_CELL: usize = 64;
const RECORD_VALUE: usize = 72;
const RECORD_ID: usize = 88;
const RECORD_FRAME: usize = 92;
const RATE_WINDOW: u32 = 15;
const HOUSE_ORDERS_PER_WINDOW: usize = 4;
const MAX_PENDING_CLIENT_ORDERS: usize = 4_096;

/// The real Copilot release artifact, or `VERA20K_TEST_COPILOT_WASM`.
fn copilot_wasm() -> Option<Vec<u8>> {
    if let Some(path) = std::env::var_os("VERA20K_TEST_COPILOT_WASM") {
        return Some(std::fs::read(path).expect("Copilot wasm reads"));
    }
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../skylyn-vera20k/adapters/vera20k-copilot/target/wasm32-unknown-unknown/release/skylyn_ra2_copilot.wasm",
    );
    path.is_file().then(|| std::fs::read(path).expect("Copilot wasm reads"))
}

/// An inert simulation module: its only job is to make `ext_modules.install`
/// retain the load's merged processed rules INI, which the Host's
/// `scenario_rules_ini` also supplies to `client_rules_get` in a real match.
fn rules_keepalive_module() -> Vec<u8> {
    wat::parse_str("(module (memory (export \"memory\") 1) (func (export \"on_frame\")))")
        .expect("keepalive rules module parses")
}

fn retail_scenario() -> Option<HeadlessScenario> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    Some(
        crate::headless_scenario::load_with_mod_module(
            &retail,
            MAP,
            SEED,
            session_with_computer(),
            &rules_keepalive_module(),
        )
        .expect("retail scenario loads with the rules keepalive module"),
    )
}

#[derive(Debug, Clone)]
struct HotkeyReg {
    name: String,
    chord: String,
}

#[derive(Debug, Clone)]
struct PendingClientOrder {
    actor: u64,
    command: i32,
    other: u64,
    cell: i64,
    spreadable: bool,
    min_frame: u32,
    max_frame: u32,
}

#[derive(Debug, Clone)]
enum QueuedAction {
    Order {
        commands: Vec<Command>,
        description: String,
        kind: i32,
        house_wide: bool,
        units: Vec<u64>,
    },
    Message { data: Vec<u8> },
}

/// One scheduled client order, for assertions and logs.
#[derive(Debug, Clone)]
struct SentOrder {
    frame: u32,
    kind: i32,
    house_wide: bool,
    units: Vec<u64>,
    description: String,
    scheduled: bool,
    request_numbers: Vec<i32>,
}

/// Narrow mirror of `app::ui_modules::FrameHost` + `local.rs` for tests.
struct CopilotHost {
    scene: HeadlessScenario,
    viewer_index: usize,
    viewer_house: i64,
    owner_name: String,
    automation_allowed: bool,
    cursor: Option<(u16, u16)>,
    selected: Vec<u64>,
    control_groups: Vec<(u64, i32)>,
    hotkeys: Vec<HotkeyReg>,
    storage: BTreeMap<String, Vec<u8>>,
    logs: Vec<String>,
    messages: Vec<String>,
    events: Vec<ClientEvent>,
    queued: Vec<QueuedAction>,
    unit_orders: HashMap<u64, u32>,
    house_orders: VecDeque<u32>,
    pending_orders: VecDeque<PendingClientOrder>,
    sent_orders: Vec<SentOrder>,
    refused_orders: Vec<String>,
    refused_messages: Vec<Vec<u8>>,
    pending_order_kind: Vec<i32>,
    diag: BTreeMap<String, usize>,
}

impl CopilotHost {
    fn new(scene: HeadlessScenario) -> Self {
        let viewer_index = scene
            .sim()
            .houses()
            .order()
            .iter()
            .position(|id| scene.sim().houses()[id].is_human())
            .expect("the battle has a human player");
        let viewer_house = house_ref(viewer_index);
        let owner_name = {
            let sim = scene.sim();
            let id = sim.houses().order()[viewer_index];
            sim.interner().resolve(id).to_owned()
        };
        let mut host = Self {
            scene,
            viewer_index,
            viewer_house,
            owner_name,
            automation_allowed: true,
            cursor: None,
            selected: Vec::new(),
            control_groups: Vec::new(),
            hotkeys: Vec::new(),
            storage: BTreeMap::new(),
            logs: Vec::new(),
            messages: Vec::new(),
            events: Vec::new(),
            queued: Vec::new(),
            unit_orders: HashMap::new(),
            house_orders: VecDeque::new(),
            pending_orders: VecDeque::new(),
            sent_orders: Vec::new(),
            refused_orders: Vec::new(),
            refused_messages: Vec::new(),
            pending_order_kind: Vec::new(),
            diag: BTreeMap::new(),
        };
        host.scene
            .runtime
            .simulation
            .ext_modules_mut()
            .set_automation_allowed_for_test(true);
        host.scene
            .runtime
            .simulation
            .set_client_event_forwarding(true);
        host
    }

    fn view(&self) -> ClientView<'_> {
        ClientView {
            runtime: &self.scene.runtime,
            viewer: Viewer {
                house: self.viewer_house,
                spectator: false,
                sees_whole_map: false,
            },
            local: LocalFacts {
                selected: &self.selected,
                control_groups: &self.control_groups,
            },
            source: Source::Player,
            rules_ini: None,
            rules_gate: None,
        }
    }

    fn viewer(&self) -> Viewer {
        Viewer {
            house: self.viewer_house,
            spectator: false,
            sees_whole_map: false,
        }
    }

    fn note_status(&mut self, what: String, status: Status) {
        if status != Status::Ok {
            *self.diag.entry(format!("{what} => {status:?}")).or_default() += 1;
        }
    }

    fn hotkey_id(&self, name: &str) -> Option<i32> {
        self.hotkeys
            .iter()
            .position(|h| h.name.eq_ignore_ascii_case(name))
            .and_then(|i| i32::try_from(i).ok())
    }

    fn press_hotkey(&mut self, name: &str) -> i32 {
        let id = self
            .hotkey_id(name)
            .unwrap_or_else(|| panic!("hotkey {name} is registered: {:?}", self.hotkeys));
        self.events.push(ClientEvent {
            kind: client_event::HOTKEY,
            source: Source::Mod,
            reference: 0,
            id,
            value: 0,
            data: Vec::new(),
        });
        id
    }

    fn set_cursor_cell(&mut self, cell: Option<(u16, u16)>) {
        self.cursor = cell;
    }

    fn set_selected(&mut self, units: Vec<u64>) {
        self.selected = units;
    }

    fn current_frame(&self) -> u32 {
        self.scene.sim().session().binary_frame()
    }

    /// Mirrors `FrameHost::frame`: the latest finished frame is just before
    /// the binary frame about to run.
    fn client_frame(&self) -> i32 {
        self.scene
            .sim()
            .session()
            .binary_frame()
            .saturating_sub(1) as i32
    }

    fn pick_cursor_target(&mut self, actor: u64, distance: u16) {
        let cell = self.scene.sim().entities().get(actor).map(|e| (e.position.rx(), e.position.ry()));
        if let Some((x, y)) = cell {
            self.cursor = Some((x.saturating_add(distance), y));
        }
    }

    /// Drains the simulation's client outbox as `local::deliver_outbox` does:
    /// viewer-house events, CLIENT_MODULE tagging, `other` zeroed when unseen.
    fn collect_outbox(&mut self) {
        let outbox = self.scene.runtime.simulation.take_client_outbox();
        if outbox.is_empty() {
            return;
        }
        let viewer_house = self.viewer_house;
        for notify in outbox.notifies {
            if notify.to == viewer_house && viewer_house != 0 {
                self.events.push(ClientEvent {
                    kind: client_event::NOTIFY,
                    source: notify.source,
                    reference: 0,
                    id: notify.id,
                    value: 0,
                    data: notify.data,
                });
            }
        }
        let mut records: Vec<Vec<u8>> = outbox
            .sim_events
            .into_iter()
            .filter(|event| event.house == viewer_house && viewer_house != 0)
            .map(|event| event.record.to_vec())
            .collect();
        self.tag_client_sim_events(&mut records);
        for mut record in records {
            let other = record_i64(&record, RECORD_OTHER);
            if other != 0 {
                let seen = {
                    let view = self.view();
                    client_reads::sees_object(&view, other)
                };
                if !seen {
                    record[RECORD_OTHER..RECORD_OTHER + 8].fill(0);
                }
            }
            self.events.push(ClientEvent {
                kind: client_event::SIM_EVENT,
                source: Source::Mod,
                reference: 0,
                id: -1,
                value: 0,
                data: record,
            });
        }
    }

    /// Mirrors `local.rs::tag_client_sim_events`: commands this client sent
    /// are tagged `CLIENT_MODULE` on delivery when their `Commanded` record
    /// matches a pending order.
    fn tag_client_sim_events(&mut self, records: &mut [Vec<u8>]) {
        if self.pending_orders.is_empty() {
            return;
        }
        let mut matched = vec![false; records.len()];
        for allow_spread in [false, true] {
            for (record, done) in records.iter_mut().zip(&mut matched) {
                if *done {
                    continue;
                }
                let kind = record_i32(record, RECORD_KIND);
                let is_commanded = kind == EVENT_COMMANDED
                    && record_i32(record, RECORD_ID) == command_issuer::PLAYER;
                let is_refused = kind == EVENT_ORDER_REFUSED;
                if !is_commanded && !is_refused {
                    continue;
                }
                let Ok(subject) = u64::try_from(record_i64(record, RECORD_SUBJECT)) else {
                    continue;
                };
                if subject == 0 {
                    continue;
                }
                let Ok(command) = i32::try_from(record_i64(record, RECORD_VALUE)) else {
                    continue;
                };
                let Ok(other) = u64::try_from(record_i64(record, RECORD_OTHER)) else {
                    continue;
                };
                let cell = record_i64(record, RECORD_CELL);
                let Ok(frame) = u32::try_from(record_i32(record, RECORD_FRAME)) else {
                    continue;
                };
                if allow_spread && cell == 0 {
                    continue;
                }
                let pos = self.pending_orders.iter().position(|entry| {
                    entry.actor == subject
                        && entry.command == command
                        && entry.other == other
                        && (entry.min_frame..=entry.max_frame).contains(&frame)
                        && if allow_spread {
                            entry.spreadable && cell_within_spread(entry.cell, cell, 8)
                        } else {
                            entry.cell == cell
                        }
                });
                if let Some(index) = pos {
                    self.pending_orders.remove(index);
                    *done = true;
                    if is_commanded {
                        record[RECORD_ID..RECORD_ID + 4]
                            .copy_from_slice(&command_issuer::CLIENT_MODULE.to_le_bytes());
                    }
                }
            }
        }
    }

    fn prune_house_window(&mut self, now: u32) {
        if self.house_orders.back().is_some_and(|last| *last > now) {
            self.house_orders.clear();
        }
        while self
            .house_orders
            .front()
            .is_some_and(|first| now - *first >= RATE_WINDOW)
        {
            self.house_orders.pop_front();
        }
    }

    fn order_allowed(&mut self, now: u32, house_wide: bool, units: &[u64]) -> bool {
        self.unit_orders
            .retain(|_, frame| *frame <= now && now - *frame < RATE_WINDOW);
        self.prune_house_window(now);
        if house_wide {
            self.house_orders.len() < HOUSE_ORDERS_PER_WINDOW
        } else {
            units.iter().all(|unit| !self.unit_orders.contains_key(unit))
        }
    }

    fn record_order(&mut self, now: u32, house_wide: bool, units: &[u64]) {
        if house_wide {
            self.house_orders.push_back(now);
        }
        for &unit in units {
            self.unit_orders.insert(unit, now);
        }
    }

    fn schedule_command(&mut self, payload: Command) -> Option<()> {
        let owner_name = self.owner_name.clone();
        let runtime = &mut self.scene.runtime;
        let rules = &runtime.resources.rules;
        let sim = &mut runtime.simulation;
        if !sim.can_issue_local_command(&payload, rules) {
            return None;
        }
        let owner_id = sim.interner().get(&owner_name)?;
        let record = match &payload {
            Command::QueueProduction { type_id } => Some(sim.encode_production_record(
                owner_id,
                ProductionEvent::Produce,
                *type_id,
                rules,
            )?),
            Command::CancelProductionByType { type_id, all } => Some(sim.encode_production_record(
                owner_id,
                if *all {
                    ProductionEvent::AbandonAll
                } else {
                    ProductionEvent::Abandon
                },
                *type_id,
                rules,
            )?),
            Command::PlaceReadyBuilding { type_id, rx, ry } => {
                Some(sim.encode_place_building_record(owner_id, *type_id, (*rx, *ry), rules)?)
            }
            Command::ModuleMessage { source, data } => {
                Some(sim.encode_module_message_record(owner_id, *source, data)?)
            }
            Command::LaunchSuperWeapon { .. }
            | Command::BeginPaidSuperWeapon { .. }
            | Command::CompletePaidSuperWeapon { .. }
            | Command::CancelPaidSuperWeapon { .. } => {
                Some(sim.encode_superweapon_record(owner_id, &payload, rules)?)
            }
            _ => None,
        };
        let payload = record.map_or(payload, |record| Command::SynchronizedRecord { record });
        let execute_tick = sim.session().tick();
        let envelope = match &payload {
            Command::Move { .. }
            | Command::MoveToObject { .. }
            | Command::Attack { .. }
            | Command::ForceAttackCell { .. }
            | Command::AttackMove { .. }
            | Command::Guard { .. }
            | Command::DeployMcv { .. }
            | Command::ToggleInfantryDeploy { .. }
            | Command::UnloadPassengers { .. }
            | Command::PlantC4 { .. }
            | Command::CaptureBuilding { .. }
            | Command::MegaMission { .. } => {
                let record = sim.encode_megamission_record(owner_id, &payload)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::SellBuilding { .. }
            | Command::TogglePrimaryFactory { .. }
            | Command::EjectBunker { .. } => {
                let record = sim.encode_object_action_record(owner_id, &payload)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::Stop { .. } => {
                let entity_id = match payload {
                    Command::Stop { entity_id } => entity_id,
                    _ => unreachable!(),
                };
                let record = sim.encode_stop_record(owner_id, entity_id)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::ToggleRepair { .. } => {
                let entity_id = match payload {
                    Command::ToggleRepair { entity_id } => entity_id,
                    _ => unreachable!(),
                };
                let record = sim.encode_repair_record(owner_id, entity_id)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            _ => CommandEnvelope::new(owner_id, execute_tick, payload.clone()),
        };
        sim.issue_local_command(envelope).then_some(())
    }

    fn apply_queued(&mut self) {
        let queued = std::mem::take(&mut self.queued);
        for action in queued {
            match action {
                QueuedAction::Order {
                    commands,
                    description,
                    kind,
                    house_wide,
                    units,
                } => {
                    let frame = self.current_frame();
                    let mut any = false;
                    let mut numbers = Vec::new();
                    for command in commands {
                        let request: Option<CommandRequest> = {
                            let sim = self.scene.sim();
                            let rules = &self.scene.runtime.resources.rules;
                            command_request(
                                sim.playfield_bounds(),
                                sim.playfield_size_height(),
                                sim.interner(),
                                sim.session(),
                                sim.houses(),
                                sim.resolved_terrain(),
                                rules,
                                &command,
                            )
                        };
                        if self.schedule_command(command).is_some() {
                            any = true;
                            if let Some(req) = request {
                                numbers.push(req.number);
                                if !req.actors.is_empty() && !matches!(req.number, 6 | 16 | 20) {
                                    let cell = req
                                        .cell
                                        .map_or(0, |(x, y)| super::client_cell_ref(x, y));
                                    let spreadable = req.cell.is_some()
                                        && matches!(req.number, 0 | 4 | 5 | 26);
                                    let max_frame = frame.saturating_add(90).max(frame);
                                    for actor in req.actors {
                                        if self.pending_orders.len() >= MAX_PENDING_CLIENT_ORDERS {
                                            self.pending_orders.pop_front();
                                        }
                                        self.pending_orders.push_back(PendingClientOrder {
                                            actor,
                                            command: req.number,
                                            other: req.other,
                                            cell,
                                            spreadable,
                                            min_frame: frame,
                                            max_frame,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    self.sent_orders.push(SentOrder {
                        frame,
                        kind,
                        house_wide,
                        units,
                        description,
                        scheduled: any,
                        request_numbers: numbers,
                    });
                }
                QueuedAction::Message { data } => {
                    let source = 1u8;
                    let owner_name = self.owner_name.clone();
                    let runtime = &mut self.scene.runtime;
                    let rules = &runtime.resources.rules;
                    let sim = &mut runtime.simulation;
                    if let Some(owner_id) = sim.interner().get(&owner_name)
                        && sim.can_issue_local_command(
                            &Command::ModuleMessage {
                                source,
                                data: data.clone(),
                            },
                            rules,
                        )
                        && let Some(record) =
                            sim.encode_module_message_record(owner_id, source, &data)
                    {
                        let tick = sim.session().tick();
                        let _ = sim.issue_local_command(CommandEnvelope::synchronized(record, tick));
                    }
                }
            }
        }
    }

}

fn record_i32(record: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default())
}

fn record_i64(record: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(record[at..at + 8].try_into().unwrap_or_default())
}

fn cell_within_spread(expected: i64, actual: i64, max_cells: u16) -> bool {
    let decode = |value: i64| -> Option<(u16, u16)> {
        let (x, y) = super::decode_ref(value).ok().flatten().and_then(|r| match r {
            super::Ref::Cell { x, y } => Some((x, y)),
            _ => None,
        })?;
        Some((x, y))
    };
    let (Some((ax, ay)), Some((bx, by))) = (decode(expected), decode(actual)) else {
        return false;
    };
    ax.abs_diff(bx).max(ay.abs_diff(by)) <= max_cells
}

impl ClientHost for CopilotHost {
    fn frame(&mut self) -> i32 {
        self.client_frame()
    }

    fn log(&mut self, line: &str) {
        self.logs.push(line.to_owned());
    }

    fn has_kind(&mut self, table: i32, id: i32) -> bool {
        let view = self.view();
        client_reads::has_kind(&view, table, id)
    }

    fn lookup(&mut self, kind: i32, name: &str) -> Result<(i32, Status), Invalid> {
        if kind == NAME_HOTKEY {
            return Ok(match self.hotkey_id(name) {
                Some(id) => (id, Status::Ok),
                None => (-1, Status::NotFound),
            });
        }
        if kind == NAME_NOTIFY {
            return Ok(match super::notify_id(self.scene.sim(), name) {
                Some(id) => (id, Status::Ok),
                None => (-1, Status::NotFound),
            });
        }
        let result = {
            let view = self.view();
            client_reads::lookup(&view, kind, name)
        };
        if let Ok((_, status)) = &result {
            self.note_status(format!("lookup kind={kind} name={name}"), *status);
        }
        result
    }

    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
        let result = {
            let view = self.view();
            client_reads::name_of(&view, kind, id)
        };
        if let Ok((_, status)) = &result {
            self.note_status(format!("name_of kind={kind} id={id}"), *status);
        }
        result
    }

    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        let kind = reference >> REF_KIND_SHIFT;
        let payload = reference & ((1 << REF_KIND_SHIFT) - 1);
        if kind == REF_KIND_CLIENT_GLOBAL {
            let name = vera20k_wasm_ext::property_name(prop).unwrap_or("");
            return Ok(match (payload, name) {
                (CLIENT_SETTINGS, "Viewer") => (self.viewer_house, Status::Ok),
                (CLIENT_SETTINGS, "IsSpectator") => (0, Status::Ok),
                (CLIENT_CURSOR, "Cell") => (
                    self.cursor.map_or(0, |(x, y)| super::client_cell_ref(x, y)),
                    Status::Ok,
                ),
                (CLIENT_CAMERA, "Cell") => (
                    self.cursor.map_or(0, |(x, y)| super::client_cell_ref(x, y)),
                    Status::Ok,
                ),
                (CLIENT_CURSOR, "X") | (CLIENT_CURSOR, "Y") => (0, Status::Ok),
                _ => (0, Status::Unsupported),
            });
        }
        let result = {
            let view = self.view();
            client_reads::get(&view, reference, prop)
        };
        if let Ok((_, status)) = &result {
            let name = vera20k_wasm_ext::property_name(prop).unwrap_or("?");
            self.note_status(
                format!("get {name} refkind={kind} ref={reference:#x}"),
                *status,
            );
        }
        result
    }

    fn find(&mut self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        let result = {
            let view = self.view();
            client_reads::find(&view, query, cap)
        };
        if let Ok((_, status)) = &result {
            self.note_status(format!("find scope={} cap={cap}", query.scope), *status);
        }
        result
    }

    fn var_get(&mut self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        let view = self.view();
        client_reads::var_get(&view, scope, var)
    }

    fn set(&mut self, _reference: i64, _prop: i32, _value: i64) -> Result<Status, Invalid> {
        Ok(Status::Refused)
    }

    fn set_bytes(&mut self, _reference: i64, _prop: i32, _bytes: &[u8]) -> Result<Status, Invalid> {
        Ok(Status::Refused)
    }

    fn node_create(
        &mut self,
        _kind: i32,
        _parent: i64,
        _init: &[NodeInit],
    ) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }

    fn node_remove(&mut self, _node: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }

    fn node_find(&mut self, _name: &str) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::NotFound))
    }

    fn action(
        &mut self,
        kind: i32,
        _target: i64,
        _params: &ActionParams,
        text: &str,
        extra: &[u8],
    ) -> Result<Status, Invalid> {
        match kind {
            client::client_action::SHOW_MESSAGE => {
                if text.is_empty() {
                    return Ok(Status::Refused);
                }
                self.messages.push(text.to_owned());
                Ok(Status::Ok)
            }
            client::client_action::REGISTER_HOTKEY => {
                let chord = std::str::from_utf8(extra)
                    .map_err(|_| Invalid("RegisterHotkey: chord not UTF-8".into()))?;
                if text.is_empty() || text.len() > 64 {
                    return Err(Invalid("RegisterHotkey: bad name".into()));
                }
                let valid_chord = chord.starts_with("Ctrl+Alt+")
                    && chord
                        .rsplit('+')
                        .next()
                        .is_some_and(|k| k.len() == 1 && k.as_bytes()[0].is_ascii_alphabetic());
                if let Some(existing) = self
                    .hotkeys
                    .iter_mut()
                    .find(|h| h.name.eq_ignore_ascii_case(text))
                {
                    existing.chord = chord.to_owned();
                } else {
                    self.hotkeys.push(HotkeyReg {
                        name: text.to_owned(),
                        chord: chord.to_owned(),
                    });
                }
                Ok(if valid_chord { Status::Ok } else { Status::Refused })
            }
            client::client_action::CENTER_CAMERA | client::client_action::JUMP_CAMERA => {
                Ok(Status::Ok)
            }
            _ => Ok(Status::Unsupported),
        }
    }

    fn send_order(&mut self, order: &Order) -> Result<Status, Invalid> {
        if !self.automation_allowed {
            return Ok(Status::Refused);
        }
        if self.scene.sim().session().input_locked() {
            return Ok(Status::Refused);
        }
        let (checked, target_unseen, commands) = {
            let sim = &self.scene.runtime.simulation;
            let rules = &self.scene.runtime.resources.rules;
            let view = self.view();
            let checked = match check_client_order(
                sim.entities(),
                sim.session(),
                sim.houses(),
                rules,
                self.viewer_house,
                order,
            )? {
                Ok(checked) => checked,
                Err(status) => return Ok(status),
            };
            let target_unseen =
                checked.target_object().is_some() && !client_reads::sees_object(&view, order.target);
            let commands = if target_unseen {
                None
            } else {
                checked.commands(sim, rules)
            };
            (checked, target_unseen, commands)
        };
        if target_unseen {
            return Ok(Status::Gone);
        }
        let Some(commands) = commands else {
            return Ok(Status::NotFound);
        };
        let house_wide = checked.house_wide();
        let units = checked.units().to_vec();
        let now = self.scene.sim().session().binary_frame();
        if !self.order_allowed(now, house_wide, &units) {
            return Ok(Status::Refused);
        }
        self.record_order(now, house_wide, &units);
        self.queued.push(QueuedAction::Order {
            commands,
            description: format!(
                "kind={} target={:#x} value={:#x} units={:?}",
                order.kind, order.target, order.value, order.units
            ),
            kind: order.kind,
            house_wide,
            units,
        });
        Ok(Status::Ok)
    }

    fn send_message(&mut self, data: &[u8]) -> Result<Status, Invalid> {
        // Host's SlotOrigin::Player has no message wire source; a co-pilot's
        // client_send_message is Refused before anything enters the stream.
        if data.len() > 256 {
            return Ok(Status::Refused);
        }
        self.refused_messages.push(data.to_vec());
        Ok(Status::Refused)
    }

    fn storage_read(&mut self, key: &str) -> Result<(Option<Vec<u8>>, Status), Invalid> {
        Ok(match self.storage.get(key) {
            Some(value) => (Some(value.clone()), Status::Ok),
            None => (None, Status::NotFound),
        })
    }

    fn storage_write(&mut self, key: &str, data: &[u8]) -> Result<Status, Invalid> {
        if data.is_empty() {
            self.storage.remove(key);
        } else {
            self.storage.insert(key.to_owned(), data.to_vec());
        }
        Ok(Status::Ok)
    }

    fn status_template(&mut self, _text: &str) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }

    fn rules_get(&mut self, section: &str, key: &str) -> Result<(Option<String>, Status), Invalid> {
        let result = {
            let view = self.view();
            client_reads::rules_get(&view, section, key)
        };
        if let Ok((_, status)) = &result {
            self.note_status(format!("rules_get [{section}] {key}"), *status);
        }
        result
    }
}

/// One real `ClientModule` on a retail `HeadlessScenario`, mirroring the
/// Host's render-frame order: start, begin_frame, events, render, effects.
struct CopilotSession {
    module: ClientModule,
    host: CopilotHost,
    started: bool,
    frames_rendered: usize,
}

impl CopilotSession {
    fn new(scene: HeadlessScenario, bytes: &[u8]) -> Self {
        let mut host = CopilotHost::new(scene);
        let mut module = ClientModule::load(&bytes, Limits::PLAYER, CLIENT_FRAME_BUDGET)
            .unwrap_or_else(|e| panic!("real Copilot wasm loads: {e}"));
        for export in ["client_on_start", "client_on_events", "client_on_render"] {
            assert!(module.has_export(export), "Copilot exports {export}");
        }
        module
            .init(&mut host)
            .unwrap_or_else(|fault| panic!("Copilot client_init: {fault}"));
        Self {
            module,
            host,
            started: false,
            frames_rendered: 0,
        }
    }

    fn tick(&mut self) {
        self.host.scene.tick();
        self.host.collect_outbox();
    }

    fn render_frame(&mut self, dt: f32) {
        if !self.started {
            self.started = true;
            self.module
                .start(&mut self.host)
                .unwrap_or_else(|fault| panic!("Copilot client_on_start: {fault}"));
        }
        self.module.begin_frame();
        let events = std::mem::take(&mut self.host.events);
        if !events.is_empty() {
            self.module
                .events(&mut self.host, &events)
                .unwrap_or_else(|fault| panic!("Copilot client_on_events: {fault}"));
        }
        self.module
            .render(&mut self.host, dt, 0.0)
            .unwrap_or_else(|fault| panic!("Copilot client_on_render: {fault}"));
        self.host.apply_queued();
        self.frames_rendered += 1;
    }
}

fn human_summary(scene: &HeadlessScenario, viewer_index: usize, owner_name: &str) -> String {
    let sim = scene.sim();
    let owner = sim.houses().order()[viewer_index];
    let money = sim.houses()[&owner].economy().credits();
    let mut types: Vec<(String, usize)> = Vec::new();
    for (id, e) in sim.entities().iter_sorted() {
        if e.owner() != owner || !sim.entities().is_object_alive(id) {
            continue;
        }
        let ty = sim.interner().resolve(e.type_ref()).to_owned();
        if let Some(row) = types.iter_mut().find(|(name, _)| *name == ty) {
            row.1 += 1;
        } else {
            types.push((ty, 1));
        }
    }
    format!(
        "{owner_name}: frame={} money={money} entities={types:?}",
        sim.session().binary_frame()
    )
}

#[test]
fn probe_real_copilot_host() {
    let Some(bytes) = copilot_wasm() else {
        eprintln!("skip: no Copilot wasm");
        return;
    };
    let Some(scene) = retail_scenario() else {
        eprintln!("skip: no retail assets");
        return;
    };
    let mut session = CopilotSession::new(scene, &bytes);
    let viewer_index = session.host.viewer_index;
    let owner_name = session.host.owner_name.clone();
    eprintln!("initial: {}", human_summary(&session.host.scene, viewer_index, &owner_name));
    eprintln!(
        "rules_ini_present={} automation={}",
        session.host.scene.sim().ext_modules().rules_ini().is_some(),
        session.host.scene.sim().ext_modules().automation_allowed()
    );
    session.render_frame(0.016);
    eprintln!("hotkeys: {:?}", session.host.hotkeys);
    eprintln!("start logs: {:?}", session.host.logs);
    eprintln!("start messages: {:?}", session.host.messages);
    session.host.press_hotkey("SkyLynOpening");
    for frame in 0..300 {
        session.tick();
        session.render_frame(0.016);
        if frame % 30 == 0 || !session.host.sent_orders.is_empty() {
            if frame % 30 == 0 {
                eprintln!("frame {frame}: {}", human_summary(&session.host.scene, viewer_index, &owner_name));
                eprintln!(
                    "  orders={} refused={} logs={:?} messages={:?}",
                    session.host.sent_orders.len(),
                    session.host.refused_orders.len(),
                    session.host.logs.iter().rev().take(8).collect::<Vec<_>>(),
                    session.host.messages.iter().rev().take(4).collect::<Vec<_>>()
                );
            }
        }
    }
    eprintln!("final: {}", human_summary(&session.host.scene, viewer_index, &owner_name));
    eprintln!("orders ({}):", session.host.sent_orders.len());
    for order in &session.host.sent_orders {
        eprintln!("  {order:?}");
    }
    eprintln!("all logs:");
    for line in &session.host.logs {
        eprintln!("  {line}");
    }
    eprintln!("all messages:");
    for line in &session.host.messages {
        eprintln!("  {line}");
    }
    eprintln!("diagnostics ({}):", session.host.diag.len());
    let mut diag: Vec<_> = session.host.diag.iter().collect();
    diag.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
    for (what, count) in diag.iter().take(60) {
        eprintln!("  {count}x {what}");
    }
}
