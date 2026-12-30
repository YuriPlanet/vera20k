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
        target: i64,
        value: i64,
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
    target: i64,
    value: i64,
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
    trace: Vec<String>,
    call_counts: BTreeMap<String, usize>,
    event_kinds: BTreeMap<i32, usize>,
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
            trace: Vec::new(),
            call_counts: BTreeMap::new(),
            event_kinds: BTreeMap::new(),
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
        if self.trace.len() < 20_000 {
            self.trace.push(format!("{what} => {status:?}"));
        }
    }

    fn trace_ok(&mut self, line: String) {
        if self.trace.len() < 20_000 {
            self.trace.push(line);
        }
    }

    fn count_call(&mut self, key: String) {
        *self.call_counts.entry(key).or_default() += 1;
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
            *self
                .event_kinds
                .entry(record_i32(&record, RECORD_KIND))
                .or_default() += 1;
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
                    target,
                    value,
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
                        target,
                        value,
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
        self.count_call("lookup".into());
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
        if let Ok((value, status)) = &result {
            let what = format!("lookup kind={kind} name={name} -> {value}");
            match status {
                Status::Ok => self.trace_ok(what),
                status => self.note_status(what, *status),
            }
        }
        result
    }

    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
        self.count_call("name_of".into());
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
        self.count_call(format!("get:{}", vera20k_wasm_ext::property_name(prop).unwrap_or("?")));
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
        if let Ok((value, status)) = &result {
            let name = vera20k_wasm_ext::property_name(prop).unwrap_or("?");
            let what = format!("get {name} refkind={kind} ref={reference:#x} -> {value}");
            match status {
                Status::Ok => self.trace_ok(what),
                status => self.note_status(what, *status),
            }
        }
        result
    }

    fn find(&mut self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        self.count_call("find".into());
        let result = {
            let view = self.view();
            client_reads::find(&view, query, cap)
        };
        if let Ok((page, status)) = &result {
            let what = format!("find scope={} cap={cap} found={} scanned={} resume={:?}", query.scope, page.found.len(), page.scanned, page.resume);
            match status {
                Status::Ok => self.trace_ok(what),
                status => self.note_status(what, *status),
            }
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
            target: order.target,
            value: order.value,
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
        self.count_call("rules_get".into());
        let result = {
            let view = self.view();
            client_reads::rules_get(&view, section, key)
        };
        if let Ok((value, status)) = &result {
            let what = format!("rules_get [{section}] {key} -> {value:?}");
            match status {
                Status::Ok => self.trace_ok(what),
                status => self.note_status(what, *status),
            }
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
        if let Err(fault) = self.module.render(&mut self.host, dt, 0.0) {
            panic!(
                "Copilot client_on_render fault {fault} at binary_frame={} rendered={} orders={} messages={:?} logs={:?} trace_tail={:?} calls={:?}",
                self.host.current_frame(),
                self.frames_rendered,
                self.host.sent_orders.len(),
                self.host.messages,
                self.host.logs,
                self.host.trace.iter().rev().take(40).collect::<Vec<_>>(),
                self.host.call_counts,
            );
        }
        self.host.apply_queued();
        self.frames_rendered += 1;
    }
}

fn human_units(scene: &HeadlessScenario, viewer_index: usize) -> Vec<(u64, String)> {
    let sim = scene.sim();
    let owner = sim.houses().order()[viewer_index];
    sim.entities()
        .iter_sorted()
        .filter_map(|(id, e)| {
            (e.owner() == owner
                && sim.entities().is_object_alive(id)
                && !e.category().is_structure())
                .then(|| (id, sim.interner().resolve(e.type_ref()).to_owned()))
        })
        .collect()
}

fn first_human_unit(scene: &HeadlessScenario, viewer_index: usize, type_name: &str) -> Option<u64> {
    human_units(scene, viewer_index)
        .into_iter()
        .find(|(_, ty)| ty == type_name)
        .map(|(id, _)| id)
}

fn unit_cell(scene: &HeadlessScenario, unit: u64) -> Option<(u16, u16)> {
    scene
        .sim()
        .entities()
        .get(unit)
        .map(|e| (e.position.rx(), e.position.ry()))
}

/// A free, ground-walkable cell a few cells away from `unit`.
fn open_target(scene: &HeadlessScenario, unit: u64) -> Option<(u16, u16)> {
    let (x, y) = unit_cell(scene, unit)?;
    let sim = scene.sim();
    let offsets = [
        (4i32, 0i32),
        (0, 4),
        (-4, 0),
        (0, -4),
        (3, 0),
        (0, 3),
        (-3, 0),
        (0, -3),
    ];
    offsets.into_iter().find_map(|(dx, dy)| {
        let tx = u16::try_from(i32::from(x) + dx).ok()?;
        let ty = u16::try_from(i32::from(y) + dy).ok()?;
        let on_map = sim.resolved_terrain().is_none_or(|t| t.cell(tx, ty).is_some());
        let walkable = sim
            .path_grid()
            .is_some_and(|grid| grid.is_walkable_for_infantry(tx, ty));
        let empty = sim.occupancy().get(tx, ty).is_none_or(|cell| {
            cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
        });
        (on_map && walkable && empty).then_some((tx, ty))
    })
}

fn last_message(session: &CopilotSession) -> Option<&str> {
    session.host.messages.last().map(String::as_str)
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
#[ignore = "diagnostic probe; run with --ignored and COPILOT_PROBE_HOTKEY/COPILOT_PROBE_FRAMES"]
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
    let hotkey = std::env::var("COPILOT_PROBE_HOTKEY").unwrap_or_else(|_| "SkyLynFront".to_owned());
    let frames: usize = std::env::var("COPILOT_PROBE_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1200);
    eprintln!("pressing {hotkey} for {frames} frames");
    session.host.press_hotkey(&hotkey);
    for frame in 0..frames {
        session.tick();
        session.render_frame(0.016);
        if frame % 150 == 0 {
            eprintln!("frame {frame}: {}", human_summary(&session.host.scene, viewer_index, &owner_name));
            eprintln!(
                "  orders={} logs={:?} messages={:?}",
                session.host.sent_orders.len(),
                session.host.logs.iter().rev().take(6).collect::<Vec<_>>(),
                session.host.messages.iter().rev().take(4).collect::<Vec<_>>()
            );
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
    eprintln!("trace count={} last={:?}", session.host.trace.len(), session.host.trace.iter().rev().take(12).collect::<Vec<_>>());
    eprintln!("refused messages={} event_kinds={:?} diag={:?}", session.host.refused_messages.len(), session.host.event_kinds, diag.iter().take(12).collect::<Vec<_>>());
    {
        let view = session.host.view();
        for name in ["Factory.Building.Type", "Factory.Building.Queued", "Factory.Building.Ready"] {
            let value = client_reads::get(&view, house_ref(viewer_index), prop(name));
            eprintln!("final host read {name} = {value:?}");
        }
        for (id, ty) in human_units(&session.host.scene, viewer_index) {
            if ty == "GAPOWR" || ty == "GACNST" {
                let on_map = client_reads::get(&view, id as i64, prop("OnMap"));
                let under = client_reads::get(&view, id as i64, prop("UnderConstruction"));
                eprintln!("final object {ty}#{id}: OnMap={on_map:?} UnderConstruction={under:?}");
            }
        }
        let interesting: Vec<_> = session
            .host
            .trace
            .iter()
            .filter(|l| l.contains("Factory.Building") || l.contains("find scope=3") || l.contains("UnderConstruction"))
            .collect();
        eprintln!("interesting trace ({} total), last 40: {:?}", interesting.len(), interesting.iter().rev().take(40).collect::<Vec<_>>());
    }
}

#[test]
fn copilot_real_host_move_probe_and_player_takeover() {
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
    session.render_frame(0.016);
    let unit = first_human_unit(&session.host.scene, viewer_index, "MTNK")
        .expect("the Battle player starts with a Grizzly");
    let start = unit_cell(&session.host.scene, unit).expect("unit cell");
    let target = open_target(&session.host.scene, unit).expect("a free nearby cell");
    session.host.set_selected(vec![unit]);
    session.host.set_cursor_cell(Some(target));
    session.host.press_hotkey("SkyLynMoveProbe");
    for _ in 0..20 {
        session.tick();
        session.render_frame(0.016);
        if !session.host.sent_orders.is_empty() {
            break;
        }
    }
    assert!(
        session
            .host
            .sent_orders
            .iter()
            .any(|o| o.kind == 0 && o.units == vec![unit] && o.scheduled),
        "Copilot sends a real Move order for the selected unit: {:?}",
        session.host.sent_orders
    );
    let mut moved = false;
    for _ in 0..300 {
        session.tick();
        session.render_frame(0.016);
        if unit_cell(&session.host.scene, unit).is_some_and(|cell| cell != start) {
            moved = true;
            break;
        }
    }
    assert!(moved, "the Host executed the Copilot Move order: {start:?} -> {target:?}");
    // A real player command (issuer Player) to the same actor is forwarded as
    // a SimEvent; Copilot must cancel and reserve the actor.
    let orders_before = session.host.sent_orders.len();
    let player_target = open_target(&session.host.scene, unit).expect("player target cell");
    let issued = session.host.schedule_command(Command::Move {
        entity_id: unit,
        target_rx: player_target.0,
        target_ry: player_target.1,
    });
    assert!(issued.is_some(), "the real player command enters the Host stream");
    for _ in 0..10 {
        session.tick();
        session.render_frame(0.016);
    }
    assert!(
        session
            .host
            .messages
            .iter()
            .any(|m| m.contains("player control")),
        "Copilot saw the player Commanded event and yielded: {:?}",
        session.host.messages
    );
    // Rearming the probe must now refuse the held actor and send nothing.
    session.host.set_selected(vec![unit]);
    session.host.set_cursor_cell(Some(player_target));
    session.host.press_hotkey("SkyLynMoveProbe");
    session.tick();
    session.render_frame(0.016);
    assert!(
        last_message(&session).is_some_and(|m| m.contains("held unit")),
        "manual hold survives player takeover: {:?}",
        session.host.messages
    );
    assert_eq!(session.host.sent_orders.len(), orders_before);
    eprintln!("move probe orders: {:?}", session.host.sent_orders);
    eprintln!("move probe messages: {:?}", session.host.messages);
    eprintln!("move probe logs: {:?}", session.host.logs);
}

#[test]
fn copilot_real_host_manual_hold_toggle_blocks_and_releases() {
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
    session.render_frame(0.016);
    let unit = first_human_unit(&session.host.scene, viewer_index, "MTNK")
        .expect("a Grizzly");
    let target = open_target(&session.host.scene, unit).expect("a free cell");
    session.host.set_selected(vec![unit]);
    session.host.set_cursor_cell(Some(target));
    session.host.press_hotkey("SkyLynManualHold");
    session.tick();
    session.render_frame(0.016);
    assert!(
        last_message(&session).is_some_and(|m| m.contains("reserved for player")),
        "hold hotkey reserves the selected unit: {:?}",
        session.host.messages
    );
    session.host.press_hotkey("SkyLynMoveProbe");
    session.tick();
    session.render_frame(0.016);
    assert!(
        last_message(&session).is_some_and(|m| m.contains("held unit")),
        "held unit cannot be armed: {:?}",
        session.host.messages
    );
    assert!(session.host.sent_orders.is_empty());
    session.host.press_hotkey("SkyLynManualHold");
    session.tick();
    session.render_frame(0.016);
    assert!(
        last_message(&session).is_some_and(|m| m.contains("holds released")),
        "second hold press releases: {:?}",
        session.host.messages
    );
    session.host.press_hotkey("SkyLynMoveProbe");
    for _ in 0..10 {
        session.tick();
        session.render_frame(0.016);
        if !session.host.sent_orders.is_empty() {
            break;
        }
    }
    assert!(
        session.host.sent_orders.iter().any(|o| o.kind == 0 && o.scheduled),
        "released unit can be ordered: {:?}",
        session.host.sent_orders
    );
}

fn human_structures(scene: &HeadlessScenario, viewer_index: usize) -> Vec<(u64, String)> {
    let sim = scene.sim();
    let owner = sim.houses().order()[viewer_index];
    sim.entities()
        .iter_sorted()
        .filter_map(|(id, e)| {
            let on_map = sim
                .entities()
                .hot_of(id)
                .is_some_and(|row| !row.status().in_limbo());
            (e.owner() == owner
                && sim.entities().is_object_alive(id)
                && e.category().is_structure()
                && on_map)
                .then(|| (id, sim.interner().resolve(e.type_ref()).to_owned()))
        })
        .collect()
}

fn human_credits(scene: &HeadlessScenario, viewer_index: usize) -> i32 {
    let sim = scene.sim();
    let owner = sim.houses().order()[viewer_index];
    sim.houses()[&owner].economy().credits()
}

#[test]
fn copilot_real_host_opening_deploys_builds_and_places() {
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
    session.render_frame(0.016);
    session.host.press_hotkey("SkyLynOpening");
    let mut saw_deploy = false;
    let mut saw_queue = false;
    let mut saw_place = false;
    let mut first_building_frame = None;
    let mut first_place_frame = None;
    for frame in 0..1500 {
        session.tick();
        session.render_frame(0.016);
        for order in &session.host.sent_orders {
            if !order.scheduled {
                continue;
            }
            match order.kind {
                6 => saw_deploy = true,
                9 => {
                    saw_queue = true;
                    if first_building_frame.is_none() {
                        first_building_frame = Some(frame);
                    }
                }
                12 => {
                    saw_place = true;
                    if first_place_frame.is_none() {
                        first_place_frame = Some(frame);
                    }
                }
                _ => {}
            }
        }
        if saw_place && human_structures(&session.host.scene, viewer_index).len() >= 2 {
            break;
        }
    }
    let structures = human_structures(&session.host.scene, viewer_index);
    eprintln!(
        "opening: deploy={saw_deploy} queue={saw_queue} place={saw_place} first_build={first_building_frame:?} first_place={first_place_frame:?} structures={structures:?}"
    );
    eprintln!("opening orders: {:?}", session.host.sent_orders);
    eprintln!("opening messages: {:?}", session.host.messages);
    eprintln!("opening logs: {:?}", session.host.logs);
    assert!(saw_deploy, "Opening deploys the MCV");
    assert!(saw_queue, "Opening queues a building");
    assert!(saw_place, "Opening places a ready building");
    assert!(
        structures.iter().any(|(_, ty)| ty == "GACNST"),
        "GACNST exists: {structures:?}"
    );
    assert!(
        structures.len() >= 2,
        "at least one placed building besides GACNST exists: {structures:?}"
    );
}

#[test]
fn copilot_real_host_economy_harvests_after_construction() {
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
    session.render_frame(0.016);
    session.host.press_hotkey("SkyLynEconomy");
    let mut credits_after_spend = i32::MAX;
    let mut max_later_credits = i32::MIN;
    let mut harvest_orders = 0usize;
    let mut saw_refinery = false;
    let mut saw_weapons = false;
    let mut saw_miner = false;
    let mut harvest_at = None;
    let mut harvest_credits = 0;
    let mut mining_credit_gain = false;
    let initial_credits = human_credits(&session.host.scene, viewer_index);
    for frame in 0..6000 {
        session.tick();
        session.render_frame(0.016);
        harvest_orders = session
            .host
            .sent_orders
            .iter()
            .filter(|o| o.scheduled && o.kind == 26)
            .count();
        let structures = human_structures(&session.host.scene, viewer_index);
        saw_refinery = structures.iter().any(|(_, ty)| ty == "GAREFN");
        saw_weapons = structures.iter().any(|(_, ty)| ty == "GAWEAP");
        saw_miner = human_units(&session.host.scene, viewer_index)
            .iter()
            .any(|(_, ty)| ty == "CMIN");
        let credits = human_credits(&session.host.scene, viewer_index);
        if saw_refinery {
            credits_after_spend = credits_after_spend.min(credits);
            max_later_credits = max_later_credits.max(credits);
        }
        if saw_refinery && saw_weapons && harvest_at.is_none() {
            harvest_at = Some(frame);
            harvest_credits = credits;
        }
        if let Some(_at) = harvest_at {
            if credits >= harvest_credits + 300 {
                mining_credit_gain = true;
            }
            if mining_credit_gain || frame == 5999 {
                break;
            }
        }
    }
    let final_credits = human_credits(&session.host.scene, viewer_index);
    let structures = human_structures(&session.host.scene, viewer_index);
    let units = human_units(&session.host.scene, viewer_index);
    eprintln!(
        "economy: credits {initial_credits} -> min_after_refinery={credits_after_spend} max_after_refinery={max_later_credits} final={final_credits} harvest_orders={harvest_orders} refinery={saw_refinery} structures={structures:?} units={units:?}"
    );
    eprintln!("economy orders: {:?}", session.host.sent_orders);
    eprintln!("economy messages: {:?}", session.host.messages);
    eprintln!("economy logs: {:?}", session.host.logs);
    assert!(saw_refinery, "Economy builds and places a Refinery");
    assert!(saw_weapons, "Economy continues to a Weapons Factory");
    assert!(saw_miner, "the placed Refinery provides a real mining unit (CMIN)");
    assert!(
        mining_credit_gain,
        "mining credits rise after the base is placed: at={harvest_at:?} credits_at_base={harvest_credits} final={final_credits} harvest_orders={harvest_orders}"
    );
}

#[test]
fn copilot_real_host_reinforce_produces_units() {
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
    session.render_frame(0.016);
    // Keep a small cadre (one Grizzly and one GI) so the real starting army
    // does not already meet the legacy ARMY_TO_ATTACK roster ceiling.
    {
        let mut kept = (false, false);
        let units = human_units(&session.host.scene, viewer_index);
        for (id, ty) in units {
            let keep = match ty.as_str() {
                "MTNK" if !kept.0 => {
                    kept.0 = true;
                    true
                }
                "E1" if !kept.1 => {
                    kept.1 = true;
                    true
                }
                "AMCV" => true,
                _ => false,
            };
            if !keep {
                session
                    .host
                    .scene
                    .runtime
                    .simulation
                    .despawn_entity_for_test(id);
            }
        }
    }
    let initial_units = human_units(&session.host.scene, viewer_index)
        .iter()
        .filter(|(_, ty)| ty != "CMIN")
        .count();
    session.host.press_hotkey("SkyLynReinforce");
    let mut produced = false;
    for frame in 0..7000 {
        session.tick();
        session.render_frame(0.016);
        let units = human_units(&session.host.scene, viewer_index);
        let combat_units = units.iter().filter(|(_, ty)| ty != "CMIN").count();
        if combat_units > initial_units {
            produced = true;
            eprintln!("reinforce: produced at frame {frame}: {units:?}");
            break;
        }
    }
    let units = human_units(&session.host.scene, viewer_index);
    let structures = human_structures(&session.host.scene, viewer_index);
    eprintln!(
        "reinforce: initial_units={initial_units} produced={produced} final_units={} structures={structures:?} units={units:?}",
        units.len()
    );
    eprintln!("reinforce orders: {:?}", session.host.sent_orders);
    eprintln!("reinforce messages: {:?}", session.host.messages);
    eprintln!("reinforce logs: {:?}", session.host.logs);
    assert!(produced, "Reinforce produced a new unit: {units:?}");
}

#[test]
fn copilot_real_host_player_command_takeover_holds_actor_and_preserves_run() {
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
    session.render_frame(0.016);
    session.host.press_hotkey("SkyLynOpening");
    for _ in 0..5 {
        session.tick();
        session.render_frame(0.016);
    }
    assert!(
        session.host.sent_orders.iter().any(|o| o.scheduled && o.kind == 6),
        "Opening has begun with a real deploy order: {:?}",
        session.host.sent_orders
    );
    let unit = first_human_unit(&session.host.scene, viewer_index, "MTNK")
        .expect("a Grizzly");
    let start = unit_cell(&session.host.scene, unit).expect("unit cell");
    let target = open_target(&session.host.scene, unit).expect("a free cell");
    assert!(
        session
            .host
            .schedule_command(Command::Move {
                entity_id: unit,
                target_rx: target.0,
                target_ry: target.1,
            })
            .is_some(),
        "the player command enters the Host stream"
    );
    let mut saw_player_control = false;
    for _ in 0..20 {
        session.tick();
        session.render_frame(0.016);
        if session.host.messages.iter().any(|m| m.contains("player control")) {
            saw_player_control = true;
            break;
        }
    }
    assert!(
        saw_player_control,
        "Copilot observes the real Player Commanded event: {:?}",
        session.host.messages
    );
    // Actor-scoped player takeover: the exact Grizzly is held (its own AI
    // intents cancelled), while the unrelated Opening run keeps queueing and
    // placing buildings and its ticketless attempts stay observable.
    let orders_at_takeover = session.host.sent_orders.len();
    let mut moved = false;
    let mut unrelated_frame: Option<usize> = None;
    let mut held_ordered = false;
    for frame in 0..800 {
        session.tick();
        session.render_frame(0.016);
        if unit_cell(&session.host.scene, unit).is_some_and(|cell| cell != start) {
            moved = true;
        }
        for order in &session.host.sent_orders[orders_at_takeover.min(session.host.sent_orders.len())..] {
            if !order.scheduled {
                continue;
            }
            if order.units == vec![unit] && matches!(order.kind, 0 | 3 | 4 | 21) {
                held_ordered = true;
            }
            if matches!(order.kind, 9 | 12) && unrelated_frame.is_none() {
                unrelated_frame = Some(frame);
            }
        }
        if moved && unrelated_frame.is_some_and(|f| frame >= f + 40) {
            break;
        }
    }
    assert!(moved, "the player's move executed in the Host: {start:?} -> {target:?}");
    assert!(
        unrelated_frame.is_some(),
        "unrelated Opening queue/place orders continue after the actor hold: {:?}",
        session.host.sent_orders
    );
    assert!(
        !held_ordered,
        "the held Grizzly receives no new AI order: {:?}",
        session.host.sent_orders
    );
    eprintln!("takeover messages: {:?}", session.host.messages);
    eprintln!("takeover orders: {:?}", session.host.sent_orders);
}

/// Duplicate client render for the same simulation frame must not run a second
/// strategy tick, duplicate logical intents or re-issue native orders.
#[test]
fn copilot_real_host_duplicate_render_does_not_duplicate_strategy_or_orders() {
    let Some(bytes) = copilot_wasm() else {
        eprintln!("skip: no Copilot wasm");
        return;
    };
    let Some(scene_a) = retail_scenario() else {
        eprintln!("skip: no retail assets");
        return;
    };
    let Some(scene_b) = retail_scenario() else {
        eprintln!("skip: no retail assets");
        return;
    };
    let mut single = CopilotSession::new(scene_a, &bytes);
    let mut triple = CopilotSession::new(scene_b, &bytes);
    single.render_frame(0.016);
    triple.render_frame(0.016);
    single.host.press_hotkey("SkyLynOpening");
    triple.host.press_hotkey("SkyLynOpening");
    for _ in 0..200 {
        single.tick();
        single.render_frame(0.016);
        triple.tick();
        triple.render_frame(0.016);
        triple.render_frame(0.016);
        triple.render_frame(0.016);
        let queued = |s: &CopilotSession| s.host.sent_orders.iter().filter(|o| o.scheduled && o.kind == 9).count();
        if queued(&single) > 0 && queued(&triple) > 0 {
            break;
        }
    }
    let key = |o: &SentOrder| (o.frame, o.kind, o.target, o.value, o.units.clone(), o.scheduled, o.request_numbers.clone());
    let one: Vec<_> = single.host.sent_orders.iter().map(key).collect();
    let many: Vec<_> = triple.host.sent_orders.iter().map(key).collect();
    assert!(
        one.iter().filter(|o| o.5 && o.1 == 6).count() == 1 && one.iter().any(|o| o.5 && o.1 == 9),
        "control Opening issues deploy then building queue: {:?}",
        single.host.sent_orders
    );
    assert_eq!(
        one, many,
        "triple render per sim frame yields identical strategy orders: single={:?} triple={:?}",
        single.host.sent_orders, triple.host.sent_orders
    );
    eprintln!("duplicate-render opening orders: {:?}", single.host.sent_orders);
}

#[test]
fn copilot_real_host_duplicate_render_probe_sends_single_move() {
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
    session.render_frame(0.016);
    let unit = first_human_unit(&session.host.scene, viewer_index, "MTNK")
        .expect("the Battle player starts with a Grizzly");
    let target = open_target(&session.host.scene, unit).expect("a free nearby cell");
    session.host.set_selected(vec![unit]);
    session.host.set_cursor_cell(Some(target));
    session.host.press_hotkey("SkyLynMoveProbe");
    for _ in 0..12 {
        session.tick();
        session.render_frame(0.016);
        session.render_frame(0.016);
        session.render_frame(0.016);
        if !session.host.sent_orders.is_empty() {
            break;
        }
    }
    for _ in 0..12 {
        session.tick();
        session.render_frame(0.016);
        session.render_frame(0.016);
        session.render_frame(0.016);
    }
    let moves: Vec<_> = session.host.sent_orders.iter().filter(|o| o.scheduled && o.kind == 0 && o.units == vec![unit]).collect();
    assert_eq!(
        moves.len(), 1,
        "duplicate render issues exactly one real Move for the probe: {:?}",
        session.host.sent_orders
    );
    eprintln!("duplicate-render probe orders: {:?}", session.host.sent_orders);
}

/// Multi-actor takeover: the player takes one combat unit during a shared
/// Front run; only that exact actor is held and excluded from AI orders while
/// other actors' tasks and the shared run keep progressing.
#[test]
fn copilot_real_host_player_command_holds_exact_actor_and_front_keeps_others() {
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
    session.render_frame(0.016);
    let _enemy = spawn_enemy_near_human(&mut session.host.scene, viewer_index, "GAPOWR")
        .expect("a free cell for a hostile contact");
    {
        let mut fighters = 0usize;
        for (id, ty) in human_units(&session.host.scene, viewer_index) {
            let keep = if ty == "AMCV" {
                true
            } else if fighters < 3 {
                fighters += 1;
                true
            } else {
                false
            };
            if !keep {
                session.host.scene.runtime.simulation.despawn_entity_for_test(id);
            }
        }
    }
    session.host.press_hotkey("SkyLynFront");
    let mut held = None;
    for _ in 0..1500 {
        session.tick();
        session.render_frame(0.016);
        if let Some(order) = session.host.sent_orders.iter().find(|o| {
            o.scheduled && matches!(o.kind, 3 | 4 | 21) && o.units.len() == 1
        }) {
            held = Some(order.units[0]);
            break;
        }
    }
    let held = held.expect("Front issues a real combat order for one fighter");
    let start = unit_cell(&session.host.scene, held).expect("held unit cell");
    let target = open_target(&session.host.scene, held).expect("a free target cell");
    assert!(
        session
            .host
            .schedule_command(Command::Move {
                entity_id: held,
                target_rx: target.0,
                target_ry: target.1,
            })
            .is_some(),
        "the player command enters the Host stream"
    );
    let mut saw_player_control = false;
    for _ in 0..20 {
        session.tick();
        session.render_frame(0.016);
        if session.host.messages.iter().any(|m| m.contains("player control")) {
            saw_player_control = true;
            break;
        }
    }
    assert!(
        saw_player_control,
        "Copilot observes the real Player Commanded event: {:?}",
        session.host.messages
    );
    let orders_at_takeover = session.host.sent_orders.len();
    let mut moved = false;
    let mut unrelated: Option<usize> = None;
    let mut held_ordered = false;
    for frame in 0..1800 {
        session.tick();
        session.render_frame(0.016);
        if unit_cell(&session.host.scene, held).is_some_and(|cell| cell != start) {
            moved = true;
        }
        for order in &session.host.sent_orders[orders_at_takeover.min(session.host.sent_orders.len())..] {
            if !order.scheduled {
                continue;
            }
            if order.units.contains(&held) && matches!(order.kind, 3 | 4 | 21) {
                held_ordered = true;
            }
            if !order.units.contains(&held) && matches!(order.kind, 3 | 4 | 21 | 9 | 12)
                && unrelated.is_none()
            {
                unrelated = Some(frame);
            }
        }
        if moved && unrelated.is_some_and(|f| frame >= f + 60) {
            break;
        }
    }
    assert!(moved, "the player's move executed for the taken-over unit: {start:?} -> {target:?}");
    assert!(
        !held_ordered,
        "the held exact actor receives no new AI combat order: {:?}",
        session.host.sent_orders
    );
    assert!(
        unrelated.is_some(),
        "other actors' Front/Opening tasks continue while the exact actor is held: {:?}",
        session.host.sent_orders
    );
    eprintln!("front-hold held={held} messages: {:?}", session.host.messages);
    eprintln!("front-hold orders: {:?}", session.host.sent_orders);
}

/// Spawns a small hostile infantry near the player's first unit so a combat
/// projection has a real visible contact. Returns the spawned object id.
fn spawn_enemy_near_human(scene: &mut HeadlessScenario, viewer_index: usize, type_name: &str) -> Option<u64> {
    let (unit, enemy_names) = {
        let sim = scene.sim();
        let unit = human_units(scene, viewer_index)
            .into_iter()
            .find(|(_, ty)| ty == "MTNK")
            .or_else(|| {
                human_units(scene, viewer_index)
                    .into_iter()
                    .find(|(_, ty)| ty == "AMCV")
            })
            .map(|(id, _)| id)?;
        let enemy_names: Vec<String> = sim
            .houses()
            .order()
            .iter()
            .copied()
            .filter(|id| {
                let house = &sim.houses()[id];
                !house.is_human() && !house.is_defeated() && !house.multiplay_passive()
            })
            .map(|id| sim.interner().resolve(id).to_owned())
            .collect();
        if enemy_names.is_empty() {
            return None;
        }
        (unit, enemy_names)
    };
    let (x, y) = unit_cell(scene, unit)?;
    let mut candidates = Vec::new();
    for radius in 2i32..=6 {
        for (dx, dy) in [
            (radius, 0),
            (0, radius),
            (-radius, 0),
            (0, -radius),
            (radius, radius),
            (-radius, -radius),
            (radius, -radius),
            (-radius, radius),
        ] {
            let (Ok(rx), Ok(ry)) = (
                u16::try_from(i32::from(x) + dx),
                u16::try_from(i32::from(y) + dy),
            ) else {
                continue;
            };
            let (walkable, empty) = {
                let sim = scene.sim();
                let cells = if type_name == "E1" {
                    vec![(rx, ry)]
                } else {
                    vec![
                        (rx, ry),
                        (rx.saturating_add(1), ry),
                        (rx, ry.saturating_add(1)),
                        (rx.saturating_add(1), ry.saturating_add(1)),
                    ]
                };
                let walkable = cells.iter().all(|&(cx, cy)| {
                    sim.path_grid()
                        .is_some_and(|grid| grid.is_walkable_for_infantry(cx, cy))
                        && sim.resolved_terrain().is_none_or(|t| t.cell(cx, cy).is_some())
                });
                let empty = cells.iter().all(|&(cx, cy)| {
                    sim.occupancy().get(cx, cy).is_none_or(|cell| {
                        cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
                    })
                });
                (walkable, empty)
            };
            if walkable && empty {
                candidates.push((rx, ry));
            }
        }
    }
    for (rx, ry) in candidates {
        for enemy_name in &enemy_names {
            let spawned = {
                let rules = &scene.runtime.resources.rules;
                let sim = &mut scene.runtime.simulation;
                let z = crate::sim::world::terrain_cell_level(sim.resolved_terrain(), rx, ry).unwrap_or(0);
                sim.spawn_object_at_height(type_name, enemy_name.as_str(), rx, ry, 0, z, rules)
            };
            let Some(id) = spawned else { continue };
            let visible = {
                let view = ClientView {
                    runtime: &scene.runtime,
                    viewer: Viewer {
                        house: house_ref(viewer_index),
                        spectator: false,
                        sees_whole_map: false,
                    },
                    local: LocalFacts::default(),
                    source: Source::Player,
                    rules_ini: None,
                    rules_gate: None,
                };
                client_reads::sees_object(&view, id as i64)
            };
            if visible {
                return Some(id);
            }
            scene.runtime.simulation.despawn_entity_for_test(id);
        }
    }
    None
}

#[test]
fn copilot_real_host_front_issues_combat_orders() {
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
    session.render_frame(0.016);
    let enemy = spawn_enemy_near_human(&mut session.host.scene, viewer_index, "GAPOWR")
        .expect("a free cell for a hostile contact");
    // Keep three mobile fighters plus the MCV (low survey budget, so the
    // non-autonomous contacts scan runs). The hostile building is spawned
    // 2..6 cells from an idle MTNK (visible_enemies) and the MTNK starts ~7
    // cells from the future Yard, so the contact is both visible and inside
    // BASE_RAID_CELLS=18, letting the real local-raid March path respond.
    {
        let mut fighters = 0usize;
        for (id, ty) in human_units(&session.host.scene, viewer_index) {
            let keep = if ty == "AMCV" {
                true
            } else if fighters < 3 {
                fighters += 1;
                true
            } else {
                false
            };
            if !keep {
                session.host.scene.runtime.simulation.despawn_entity_for_test(id);
            }
        }
    }
    let initial_health = session
        .host
        .scene
        .sim()
        .entities()
        .hot_of(enemy)
        .map(|row| row.health().current());
    session.host.press_hotkey("SkyLynFront");
    let mut combat_orders = Vec::new();
    let mut health_now = initial_health;
    for frame in 0..5200 {
        session.tick();
        session.render_frame(0.016);
        for order in &session.host.sent_orders {
            if order.scheduled && matches!(order.kind, 3 | 4 | 21) {
                if !combat_orders.iter().any(|o: &SentOrder| {
                    o.kind == order.kind && o.target == order.target && o.frame == order.frame
                }) {
                    combat_orders.push(order.clone());
                }
            }
        }
        let sim = session.host.scene.sim();
        let alive = sim.entities().is_object_alive(enemy);
        health_now = if alive {
            sim.entities().hot_of(enemy).map(|row| row.health().current())
        } else {
            Some(0)
        };
        if combat_orders.len() >= 2
            && health_now.is_some_and(|hp| initial_health.is_none_or(|ihp| hp < ihp))
        {
            eprintln!("front: combat orders and damage at frame {frame}");
            break;
        }
    }
    eprintln!(
        "front: initial_enemy_health={initial_health:?} now={health_now:?} combat_orders={combat_orders:?}"
    );
    eprintln!("front orders: {:?}", session.host.sent_orders);
    eprintln!("front messages: {:?}", session.host.messages);
    eprintln!("front logs: {:?}", session.host.logs);
    assert!(
        !combat_orders.is_empty(),
        "Front issues a real Attack/AttackMove/ForceAttack order"
    );
    assert!(
        health_now.is_some_and(|hp| initial_health.is_none_or(|ihp| hp < ihp)),
        "the hostile contact took damage from the Host-executed combat: {initial_health:?} -> {health_now:?}"
    );
}
