//! Local client state: actions (appendix 5.4), the camera and local
//! settings references (appendix 7.10), hotkeys, selection changes,
//! `Notify` and `SimEvent` delivery (appendix 4.6), and the two ways into
//! the command stream (`client_send_order`, `client_send_message`; RFC 10
//! "Communication", 6i).
//!
//! Effects that need the app (sound, camera, selection, flash, messages,
//! commands) are queued in [`LocalEffects`]; the runtime hands them to
//! [`apply`] after the call. Checks that need the world (references,
//! visibility, the order table) run during the call against the
//! [`ClientView`], so a call answers its real status.
//!
//! Limits (RFC 15.4), counted in simulation frames (`client_frame`), since
//! what they protect is the command stream:
//! - orders: each unit at most once per 15 frames, house-wide orders at
//!   most 4 per 15 frames; over either the order is `Refused` and nothing
//!   enters the stream;
//! - messages: 96 bytes; per source 2 per frame and 16 in any 15 frames.
//!
//! Events wait per source until [`LocalState::take_events`] takes them, at
//! most [`CLIENT_FRAME_EVENTS`] a frame together with the frame's pointer
//! events; at most [`MAX_PENDING_EVENTS`] wait, newer ones beyond that are
//! dropped (a module that stopped taking them must not grow memory).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use vera20k_wasm_ext::client::{
    CLIENT_CAMERA, CLIENT_CURSOR, CLIENT_FRAME_EVENTS, CLIENT_SETTINGS, REF_KIND_CLIENT_GLOBAL,
    client_action, client_event,
};
use vera20k_wasm_ext::triggers::{EVENT_COMMANDED, EVENT_ORDER_REFUSED, EventRecord};
use vera20k_wasm_ext::{
    ActionParams, ClientEvent, Invalid, Order, Source, Status, command_issuer, property_name,
    refuse_reason,
};

use super::reads::{self, ClientView};
use super::{UiModuleCtx, Viewer};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::sim::command::Command;
use crate::sim::ext_modules::orders::{CommandRequest, command_request};
use crate::sim::ext_modules::{
    ClientOutbox, Ref, check_client_order, client_cell, client_cell_ref, client_object, decode_ref,
};

/// Frames of the order and message windows (RFC 15.4).
const RATE_WINDOW: u32 = 15;
/// House-wide orders per window.
const HOUSE_ORDERS_PER_WINDOW: usize = 4;
/// Message size (RFC 15.4), shared with the Wasm ABI and command records.
pub(crate) const MAX_MESSAGE_BYTES: usize = vera20k_wasm_ext::MAX_MESSAGE_BYTES;
/// Messages per source per frame.
const MESSAGES_PER_FRAME: usize = 2;
/// Messages per source per window.
const MESSAGES_PER_WINDOW: usize = 16;
/// Hotkeys one module may register.
pub(crate) const MAX_HOTKEYS: usize = 256;
/// Hotkey name length in bytes.
const MAX_HOTKEY_NAME: usize = 64;
/// Events waiting for one source's module (the delivery backlog of 15.4).
pub(crate) const MAX_PENDING_EVENTS: usize = 32_768;
/// In-flight client-module unit orders tracked locally to tag their
/// `Commanded` `SimEvent`s with [`command_issuer::CLIENT_MODULE`].
const MAX_PENDING_CLIENT_ORDERS: usize = 4_096;
/// `EventRecord` size and field offsets (appendix "Fixed layouts").
const EVENT_RECORD_SIZE: usize = EventRecord::SIZE;
const RECORD_KIND: usize = 4;
const RECORD_SUBJECT: usize = 24;
const RECORD_OTHER: usize = 32;
const RECORD_CELL: usize = 64;
const RECORD_VALUE: usize = 72;
const RECORD_ID: usize = 88;
const RECORD_FRAME: usize = 92;

/// Modifier bits of an encoded key, as `KEYBOARDMD.INI` and the game's
/// bindings encode them (`app::input::hotkeys`): Win32 virtual key in the
/// low byte.
const SHIFT_BIT: u16 = 0x100;
const CTRL_BIT: u16 = 0x200;
const ALT_BIT: u16 = 0x400;
/// Keys the game always owns: Backspace, Tab, Enter, Esc (Options and
/// `Dismiss`), Space and Delete never take a binding (the key encoder
/// clears them), and the arrows scroll the camera.
const GAME_OWNED_KEYS: [u16; 10] = [0x08, 0x09, 0x0D, 0x1B, 0x20, 0x2E, 0x25, 0x26, 0x27, 0x28];

/// One local effect, applied by [`apply`] in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LocalEffect {
    /// `PlaySound`: a SOUNDMD index, at a cell or not positioned.
    Sound {
        sound: i32,
        cell: Option<(u16, u16)>,
    },
    /// `PlaySpeech`: an EVA (`[DialogList]`) event name.
    Speech { event: String },
    /// `CenterCamera` (`velocity` as trigger action 48) or `JumpCamera`
    /// (`None`, as action 112).
    Camera {
        cell: (u16, u16),
        velocity: Option<i32>,
    },
    /// `Select`: objects for the local selection, added or replacing.
    Select { objects: Vec<u64>, additive: bool },
    /// `FlashObject`.
    Flash { object: u64, frames: i32 },
    /// `ShowMessage`: CSF entry name or text, and its colour.
    Message { text: String, rgb: Option<[f32; 3]> },
    /// `BeginPlacement`: arm the native placement of the structure tab's
    /// ready building, as the tab's hotkey does.
    BeginPlacement { tab: crate::ui::sidebar::SidebarTab },
}

/// Metadata attached to a command from `client_send_order`: used to report a
/// local `OrderRefused` if the command fails to enter the stream and to tag
/// matching `Commanded` `SimEvent`s as [`command_issuer::CLIENT_MODULE`].
#[derive(Debug, Clone)]
pub(crate) struct TrackedOrderCommand {
    pub source: Source,
    pub house: i64,
    pub frame: u32,
    pub request: CommandRequest,
}

/// One command queued for the local player's command stream.
#[derive(Debug, Clone)]
pub(crate) struct QueuedClientCommand {
    pub command: Command,
    pub order: Option<TrackedOrderCommand>,
}

/// One in-flight unit command scheduled by `client_send_order` on this client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingClientOrder {
    actor: u64,
    command: i32,
    other: u64,
    cell: i64,
    /// True for cell-targeted MegaMissions (`Move`, `AttackMove`, `Guard` area,
    /// `Harvest`) whose destination cell may be adjusted by formation spreading.
    spreadable: bool,
    min_frame: u32,
    max_frame: u32,
}

/// What the app applies after a module call.
#[derive(Default)]
pub(crate) struct LocalEffects {
    /// Commands for the local player's command stream, in order.
    pub commands: Vec<QueuedClientCommand>,
    /// Local effects, in order.
    pub effects: Vec<LocalEffect>,
}

/// Local facts the camera and settings references read.
pub(crate) struct LocalInputs {
    /// Shared with native panel commands on this transfer.
    pub message_frame: u32,
    /// The cell at the camera's centre.
    pub camera_cell: Option<(u16, u16)>,
    /// The TechnoType ID of the building whose native placement is armed.
    pub placement: Option<u32>,
    /// How many placements a click handed to the simulation, and the last
    /// one's TechnoType ID (`MatchInputState::building_placement_submits`).
    pub placement_submits: (u32, Option<u32>),
}

/// One registered hotkey (`RegisterHotkey`).
struct Hotkey {
    name: String,
    /// The encoded key; `None` when its default key belongs to the game or
    /// names no key.
    key: Option<u16>,
}

/// One source's message window.
#[derive(Default)]
struct MessageWindow {
    /// The frames of the messages sent in the current window.
    sent: VecDeque<u32>,
}

/// Per-match local client state.
pub(crate) struct LocalState {
    /// Each slot origin's hotkeys; the ID is the index.
    hotkeys: BTreeMap<super::SlotOrigin, Vec<Hotkey>>,
    /// Every encoded key a game command is bound to, the always-owned keys
    /// included ([`Self::set_game_keys`]).
    game_keys: BTreeSet<u16>,
    /// The local selection last observed, sorted.
    selection: Vec<u64>,
    /// Events waiting for each slot origin's module.
    pending: BTreeMap<super::SlotOrigin, VecDeque<ClientEvent>>,
    /// Which slot origins have a loaded, live slot draining `pending`.
    /// Unloaded or retired origins drop pushed events without buffering.
    active: BTreeMap<super::SlotOrigin, bool>,
    /// The last frame each unit got a client order in, per origin.
    unit_orders: BTreeMap<super::SlotOrigin, HashMap<u64, u32>>,
    /// The frames of the house-wide client orders of the current window, per origin.
    house_orders: BTreeMap<super::SlotOrigin, VecDeque<u32>>,
    messages: BTreeMap<super::SlotOrigin, MessageWindow>,
    /// A replay plays: its command stream is the recording's, so orders and
    /// messages are `Refused` ([`Self::set_playback`]).
    playback: bool,
    /// The orders the module being called may still send as the player's
    /// own input (RFC 0001 0.3.0): one per Click, MapClick or Hotkey in the
    /// event batch it is handling ([`Self::begin_input`]), 0 otherwise.
    input_orders: u32,
    /// The armed placement and the submit count last observed
    /// ([`Self::observe_placement`]).
    placement: Option<u32>,
    /// `None` before the first observation: the input owner's count runs
    /// across matches.
    placement_submits: Option<u32>,
    /// In-flight unit commands scheduled via `client_send_order`, used only on
    /// this client to tag matching `Commanded` `SimEvent`s with
    /// [`command_issuer::CLIENT_MODULE`].
    pending_client_orders: VecDeque<PendingClientOrder>,
    /// Latest simulation frame observed for `pending_client_orders` pruning.
    last_order_frame: u32,
}

impl LocalState {
    pub(crate) fn new() -> Self {
        let active = [
            (super::SlotOrigin::Mod(0), true),
            (super::SlotOrigin::Map, true),
            (super::SlotOrigin::Player, true),
        ]
        .into_iter()
        .collect();
        Self {
            hotkeys: BTreeMap::new(),
            game_keys: GAME_OWNED_KEYS.into_iter().collect(),
            selection: Vec::new(),
            pending: BTreeMap::new(),
            active,
            unit_orders: BTreeMap::new(),
            house_orders: BTreeMap::new(),
            messages: BTreeMap::new(),
            playback: false,
            input_orders: 0,
            placement: None,
            placement_submits: None,
            pending_client_orders: VecDeque::new(),
            last_order_frame: 0,
        }
    }

    /// Records which client sources have live loaded slots, clearing queues
    /// for any unloaded source so events never accumulate unread.
    #[cfg(test)]
    pub(crate) fn set_active_sources(&mut self, active: [bool; Source::COUNT]) {
        let origins: Vec<super::SlotOrigin> = Source::ALL
            .into_iter()
            .filter(|&s| active[s as usize])
            .map(super::SlotOrigin::of_source)
            .collect();
        self.set_active_origins(&origins);
    }

    /// Records which client slot origins have live loaded slots.
    pub(crate) fn set_active_origins(&mut self, origins: &[super::SlotOrigin]) {
        self.active.clear();
        for &origin in origins {
            self.active.insert(origin, true);
        }
        self.pending.retain(|origin, _| self.active.contains_key(origin));
    }

    /// Stops queuing events for a retired or unloaded source and drops its
    /// unread backlog, registered hotkeys, and rate-limit state.
    #[cfg(test)]
    pub(crate) fn deactivate(&mut self, source: Source) {
        self.deactivate_origin(super::SlotOrigin::of_source(source));
    }

    /// Stops queuing events for a retired or unloaded slot origin.
    pub(crate) fn deactivate_origin(&mut self, origin: super::SlotOrigin) {
        self.active.insert(origin, false);
        self.pending.remove(&origin);
        self.hotkeys.remove(&origin);
        self.unit_orders.remove(&origin);
        self.house_orders.remove(&origin);
        self.messages.remove(&origin);
    }

    /// Drops tracked in-flight client orders (catch-up or frame rewind).
    pub(crate) fn clear_pending_orders(&mut self) {
        self.pending_client_orders.clear();
        self.last_order_frame = 0;
    }

    /// Whether a replay plays (set by the runtime each render frame).
    pub(crate) fn set_playback(&mut self, playback: bool) {
        self.playback = playback;
    }

    /// The keys the game's bindings use (`HotkeyBindings::bound_keys`):
    /// set when the match starts and again when the player rebinds. Game
    /// hotkeys always win over module hotkeys (RFC 10).
    pub(crate) fn set_game_keys(&mut self, keys: impl IntoIterator<Item = u16>) {
        self.game_keys = GAME_OWNED_KEYS.into_iter().chain(keys).collect();
    }

    /// `client_action` (appendix 5.4).
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub(crate) fn action(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        source: Source,
        kind: i32,
        target: i64,
        params: &ActionParams,
        text: &str,
        extra: &[u8],
    ) -> Result<Status, Invalid> {
        self.action_for_origin(
            effects,
            view,
            super::SlotOrigin::of_source(source),
            kind,
            target,
            params,
            text,
            extra,
        )
    }

    #[allow(clippy::too_many_arguments, reason = "mirrors action with SlotOrigin")]
    pub(crate) fn action_for_origin(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        origin: super::SlotOrigin,
        kind: i32,
        target: i64,
        params: &ActionParams,
        text: &str,
        extra: &[u8],
    ) -> Result<Status, Invalid> {
        let sim = &view.runtime.simulation;
        let cell = |reference| client_cell(sim.session(), reference);
        Ok(match kind {
            client_action::PLAY_SOUND => {
                if params.id < 0 {
                    return Ok(Status::NotFound);
                }
                let cell = match target {
                    0 => None,
                    _ => match cell(target)? {
                        Ok(cell) => Some(cell),
                        Err(status) => return Ok(status),
                    },
                };
                effects.effects.push(LocalEffect::Sound {
                    sound: params.id,
                    cell,
                });
                Status::Ok
            }
            client_action::PLAY_SPEECH => {
                if text.is_empty() {
                    return Ok(Status::NotFound);
                }
                effects.effects.push(LocalEffect::Speech {
                    event: text.to_owned(),
                });
                Status::Ok
            }
            client_action::CENTER_CAMERA | client_action::JUMP_CAMERA => {
                let cell = match cell(target)? {
                    Ok(cell) => cell,
                    Err(status) => return Ok(status),
                };
                let velocity = if kind == client_action::CENTER_CAMERA {
                    Some(i32::try_from(params.value).map_err(|_| {
                        Invalid(format!("camera speed {} is out of range", params.value))
                    })?)
                } else {
                    None
                };
                effects.effects.push(LocalEffect::Camera { cell, velocity });
                Status::Ok
            }
            client_action::HOME_CAMERA => Status::Unsupported,
            client_action::SELECT => {
                if extra.len() % 8 != 0 {
                    return Err(Invalid(format!(
                        "Select: {} bytes are not whole handles",
                        extra.len()
                    )));
                }
                let mut objects = Vec::with_capacity(extra.len() / 8);
                for chunk in extra.chunks_exact(8) {
                    let handle = i64::from_le_bytes(chunk.try_into().unwrap_or_default());
                    let id = client_object(handle)?;
                    // What this player cannot see, it cannot pick; the
                    // selection's own admission decides the rest.
                    if sim.entities().get(id).is_some() && reads::sees_object(view, handle) {
                        objects.push(id);
                    }
                }
                effects.effects.push(LocalEffect::Select {
                    objects,
                    additive: params.value == 1,
                });
                Status::Ok
            }
            client_action::FLASH_OBJECT => {
                let id = client_object(target)?;
                let frames = i32::try_from(params.value)
                    .ok()
                    .filter(|frames| *frames >= 0)
                    .ok_or_else(|| Invalid(format!("flash of {} frames", params.value)))?;
                if sim.entities().get(id).is_none() || !reads::sees_object(view, target) {
                    return Ok(Status::Gone);
                }
                effects
                    .effects
                    .push(LocalEffect::Flash { object: id, frames });
                Status::Ok
            }
            client_action::SHOW_MESSAGE => {
                if text.is_empty() {
                    return Ok(Status::Refused);
                }
                effects.effects.push(LocalEffect::Message {
                    text: text.to_owned(),
                    rgb: message_rgb(params.value)?,
                });
                Status::Ok
            }
            client_action::REGISTER_HOTKEY => {
                let key = std::str::from_utf8(extra)
                    .map_err(|_| Invalid("RegisterHotkey: the key is not UTF-8".into()))?;
                self.register_hotkey_for_origin(origin, text, key)?
            }
            client_action::BEGIN_PLACEMENT => {
                if self.playback || view.viewer.spectator {
                    return Ok(Status::Refused);
                }
                match ready_building_tab(view, params.id) {
                    Ok(tab) => {
                        effects.effects.push(LocalEffect::BeginPlacement { tab });
                        Status::Ok
                    }
                    Err(status) => status,
                }
            }
            _ => return Err(Invalid(format!("no client action {kind}"))),
        })
    }

    /// `RegisterHotkey`: registers `name` (again: rebinds it) with its
    /// default `key` text. A key the game owns, or one no key name
    /// matches, registers the hotkey without a key and answers `Refused`;
    /// an empty key registers it without a key and answers `Ok`.
    #[cfg(test)]
    fn register_hotkey(
        &mut self,
        source: Source,
        name: &str,
        key: &str,
    ) -> Result<Status, Invalid> {
        self.register_hotkey_for_origin(super::SlotOrigin::of_source(source), name, key)
    }

    fn register_hotkey_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        name: &str,
        key: &str,
    ) -> Result<Status, Invalid> {
        if name.is_empty() || name.len() > MAX_HOTKEY_NAME {
            return Err(Invalid(format!("hotkey name {name:?}")));
        }
        let (key, status) = match key.trim() {
            "" => (None, Status::Ok),
            text => match parse_key(text) {
                Some(key) if !self.game_owns(key) => (Some(key), Status::Ok),
                _ => (None, Status::Refused),
            },
        };
        let hotkeys = self.hotkeys.entry(origin).or_default();
        match hotkeys
            .iter()
            .position(|hotkey| hotkey.name.eq_ignore_ascii_case(name))
        {
            Some(index) => hotkeys[index].key = key,
            None if hotkeys.len() >= MAX_HOTKEYS => return Ok(Status::Refused),
            None => hotkeys.push(Hotkey {
                name: name.to_owned(),
                key,
            }),
        }
        Ok(status)
    }

    fn game_owns(&self, key: u16) -> bool {
        self.game_keys.contains(&key) || GAME_OWNED_KEYS.contains(&(key & 0xFF))
    }

    /// `client_get` on the camera or local settings (kind 6, payloads 1 and
    /// 2). The cursor (payload 3) is the tree's; asked here it answers
    /// `Unsupported`.
    pub(crate) fn global_get(
        &self,
        inputs: &LocalInputs,
        viewer: Viewer,
        reference: i64,
        prop: i32,
    ) -> Result<(i64, Status), Invalid> {
        let name = property_name(prop).ok_or_else(|| Invalid(format!("no property {prop}")))?;
        Ok(match (client_global(reference)?, name) {
            (CLIENT_CAMERA, "Cell") => match inputs.camera_cell {
                Some((x, y)) => (client_cell_ref(x, y), Status::Ok),
                None => (0, Status::Ok),
            },
            (CLIENT_SETTINGS, "Viewer") => {
                (if viewer.spectator { 0 } else { viewer.house }, Status::Ok)
            }
            (CLIENT_SETTINGS, "IsSpectator") => (i64::from(viewer.spectator), Status::Ok),
            // Camera `X`/`Y` are `later`; other local settings are not open.
            _ => (0, Status::Unsupported),
        })
    }

    /// `client_set` on the camera or local settings: nothing there is
    /// writable in version 1 (the camera moves with `JumpCamera`). Read-only
    /// properties answer `Refused`, `later` ones `Unsupported`.
    pub(crate) fn global_set(
        &mut self,
        _effects: &mut LocalEffects,
        reference: i64,
        prop: i32,
        _value: i64,
    ) -> Result<Status, Invalid> {
        let name = property_name(prop).ok_or_else(|| Invalid(format!("no property {prop}")))?;
        Ok(match (client_global(reference)?, name) {
            (CLIENT_CAMERA, "Cell") | (CLIENT_SETTINGS, "Viewer" | "IsSpectator") => {
                Status::Refused
            }
            _ => Status::Unsupported,
        })
    }

    /// `client_lookup(Hotkey, name)`: this source's hotkey, ASCII
    /// case-insensitive.
    #[cfg(test)]
    pub(crate) fn hotkey_id(&self, source: Source, name: &str) -> (i32, Status) {
        self.hotkey_id_for_origin(super::SlotOrigin::of_source(source), name)
    }

    pub(crate) fn hotkey_id_for_origin(&self, origin: super::SlotOrigin, name: &str) -> (i32, Status) {
        match self
            .hotkeys
            .get(&origin)
            .and_then(|list| list.iter().position(|h| h.name.eq_ignore_ascii_case(name)))
        {
            Some(index) => (index as i32, Status::Ok),
            None => (-1, Status::NotFound),
        }
    }

    /// A key the game did not use (game hotkeys win), as key text like
    /// `Ctrl+Alt+K` ([`key_text`] makes it from an encoded key). true: a
    /// module hotkey fired; each source's hotkeys on the key get a `Hotkey`
    /// event.
    pub(crate) fn key_down(&mut self, key: &str) -> bool {
        let Some(key) = parse_key(key) else {
            return false;
        };
        if self.game_owns(key) {
            return false;
        }
        let mut fired = false;
        let origins: Vec<super::SlotOrigin> = self.hotkeys.keys().copied().collect();
        for origin in origins {
            let ids: Vec<i32> = self
                .hotkeys
                .get(&origin)
                .map(|list| {
                    list.iter()
                        .enumerate()
                        .filter(|(_, hotkey)| hotkey.key == Some(key))
                        .map(|(id, _)| id as i32)
                        .collect()
                })
                .unwrap_or_default();
            for id in ids {
                fired = true;
                self.push_origin(
                    origin,
                    ClientEvent {
                        kind: client_event::HOTKEY,
                        source: Source::Mod,
                        reference: 0,
                        id,
                        value: 0,
                        data: Vec::new(),
                    },
                );
            }
        }
        fired
    }

    /// The local selection this render frame; a change of its members (not
    /// of their order) raises `SelectionChanged` for loaded client modules.
    /// `PlacementEnded` (appendix 4.6) for loaded client modules: `value` 1 for a
    /// placement a click handed to the simulation since the last
    /// observation (counted where it is submitted, so frames the modules
    /// missed lose none), 0 for an armed placement that went without one.
    /// A retry arms it again and ends it again.
    pub(crate) fn observe_placement(&mut self, armed: Option<u32>, submits: (u32, Option<u32>)) {
        let (count, submitted) = submits;
        let ended = |id: u32, value: i32| ClientEvent {
            id: id as i32,
            value,
            ..simple_event(client_event::PLACEMENT_ENDED)
        };
        if self.placement_submits.is_some_and(|seen| seen != count) {
            if let Some(id) = submitted.or(self.placement) {
                self.push_all(ended(id, 1));
            }
        } else if let Some(id) = self.placement
            && armed != Some(id)
        {
            self.push_all(ended(id, 0));
        }
        self.placement = armed;
        self.placement_submits = Some(count);
    }

    pub(crate) fn observe_selection(&mut self, selected: &[u64]) {
        let mut sorted = selected.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted == self.selection {
            return;
        }
        self.selection = sorted;
        self.push_all(simple_event(client_event::SELECTION_CHANGED));
    }

    /// The frame's simulation outbox: the notifications and simulation
    /// events for this player ([`outbox_events`]), for all loaded client modules.
    pub(crate) fn deliver_outbox(&mut self, outbox: &ClientOutbox, view: &ClientView<'_>) {
        let current_frame = view.runtime.simulation.session().binary_frame();
        if current_frame < self.last_order_frame {
            self.pending_client_orders.clear();
        }
        let events = outbox_events(
            outbox,
            view.viewer,
            &mut self.pending_client_orders,
            |handle| reads::sees_object(view, handle),
        );
        self.last_order_frame = current_frame;
        self.pending_client_orders
            .retain(|order| order.max_frame >= current_frame);
        for event in events {
            self.push_all(event);
        }
    }

    /// Records a unit command accepted by `try_schedule_command` so its later
    /// `Commanded` `SimEvent` is tagged with [`command_issuer::CLIENT_MODULE`].
    ///
    /// Orders whose wire encoding (`MegaMission(Unload)`) currently raises no
    /// `Commanded` event (`DeployMcv` 6, `UnloadPassengers` 16,
    /// `ToggleInfantryDeploy` 20) are skipped so stale entries cannot linger
    /// and mislabel a later player deploy command.
    pub(crate) fn record_scheduled_order(&mut self, tracked: TrackedOrderCommand, max_frame: u32) {
        if tracked.request.actors.is_empty() || matches!(tracked.request.number, 6 | 16 | 20) {
            return;
        }
        if tracked.frame < self.last_order_frame {
            self.pending_client_orders.clear();
        }
        self.last_order_frame = tracked.frame;
        let cell = tracked
            .request
            .cell
            .map_or(0, |(x, y)| client_cell_ref(x, y));
        let spreadable = tracked.request.cell.is_some()
            && matches!(tracked.request.number, 0 | 4 | 5 | 26);
        let max_frame = max_frame.max(tracked.frame);
        for actor in tracked.request.actors {
            if self.pending_client_orders.len() >= MAX_PENDING_CLIENT_ORDERS {
                self.pending_client_orders.pop_front();
            }
            self.pending_client_orders.push_back(PendingClientOrder {
                actor,
                command: tracked.request.number,
                other: tracked.request.other,
                cell,
                spreadable,
                min_frame: tracked.frame,
                max_frame,
            });
        }
    }

    /// Queues a local `OrderRefused` `SimEvent` for the sending module when a
    /// command accepted by `client_send_order` failed to enter the command
    /// stream in [`apply`].
    pub(crate) fn push_dropped_order_refusal(
        &mut self,
        tracked: &TrackedOrderCommand,
        reason: i64,
    ) {
        let cell = tracked
            .request
            .cell
            .map_or(0, |(x, y)| client_cell_ref(x, y));
        let subjects: &[u64] = if tracked.request.actors.is_empty() {
            &[0]
        } else {
            &tracked.request.actors
        };
        for &subject in subjects {
            let record = EventRecord {
                subject: subject as i64,
                other: tracked.request.other as i64,
                house: tracked.house,
                cell,
                value: i64::from(tracked.request.number),
                value2: reason,
                id: if subject == 0 { tracked.request.id } else { -1 },
                frame: tracked.frame as i32,
                ..EventRecord::empty(EVENT_ORDER_REFUSED)
            };
            self.push(
                tracked.source,
                ClientEvent {
                    data: record.to_bytes().to_vec(),
                    ..simple_event(client_event::SIM_EVENT)
                },
            );
        }
    }

    /// Lets the module of `source` about to handle `events` send one order
    /// per player input among them as the player's own (RFC 0001 0.3.0):
    /// `clicks`, the clicks the tree says were that module's own
    /// ([`super::tree::UiTree::module_input`]), and one per distinct key
    /// among its `Hotkey` events, so hotkey names sharing a key give one.
    /// What a click on a module's button orders is the player's input, as
    /// a click on the native sidebar is. Player co-pilots (`Source::Player`)
    /// are private automation modules and never receive this exemption.
    #[cfg(test)]
    pub(crate) fn begin_input(&mut self, source: Source, events: &[ClientEvent], clicks: usize) {
        self.begin_input_for_origin(super::SlotOrigin::of_source(source), events, clicks);
    }

    pub(crate) fn begin_input_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        events: &[ClientEvent],
        clicks: usize,
    ) {
        if origin.is_player() {
            self.input_orders = 0;
            return;
        }
        let empty = Vec::new();
        let hotkeys = self.hotkeys.get(&origin).unwrap_or(&empty);
        let mut keys: Vec<u16> = events
            .iter()
            .filter(|event| event.kind == client_event::HOTKEY)
            .filter_map(|event| {
                let hotkey = hotkeys.get(usize::try_from(event.id).ok()?)?;
                hotkey.key
            })
            .collect();
        keys.sort_unstable();
        keys.dedup();
        self.input_orders = u32::try_from(clicks + keys.len()).unwrap_or(u32::MAX);
    }

    /// Ends [`Self::begin_input`]: the rest of the frame's orders are
    /// automation again.
    pub(crate) fn end_input(&mut self) {
        self.input_orders = 0;
    }

    /// `client_send_order` (RFC 10, 6i): `Refused` for spectators; while the
    /// module handles input events ([`Self::begin_input`]) one order per
    /// such event goes as the player's input, outside the automation
    /// limits; otherwise only when `AutomationAllowed` and within the
    /// limits. Either way checked like `order` ([`check_client_order`]: the
    /// command table, only this player's units) and queued as the player
    /// commands it becomes.
    #[cfg(test)]
    pub(crate) fn send_order(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        source: Source,
        automation_allowed: bool,
        order: &Order,
    ) -> Result<Status, Invalid> {
        self.send_order_for_origin(
            effects,
            view,
            super::SlotOrigin::of_source(source),
            automation_allowed,
            order,
        )
    }

    pub(crate) fn send_order_for_origin(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        origin: super::SlotOrigin,
        automation_allowed: bool,
        order: &Order,
    ) -> Result<Status, Invalid> {
        if self.playback || view.viewer.spectator || view.viewer.house == 0 {
            return Ok(Status::Refused);
        }
        let input = !origin.is_player() && self.input_orders > 0;
        if !input && !automation_allowed {
            return Ok(Status::Refused);
        }
        let sim = &view.runtime.simulation;
        let rules = &view.runtime.resources.rules;
        let checked = match check_client_order(
            sim.entities(),
            sim.session(),
            sim.houses(),
            rules,
            view.viewer.house,
            order,
        )? {
            Ok(checked) => checked,
            Err(status) => return Ok(status),
        };
        if checked.target_object().is_some() && !reads::sees_object(view, order.target) {
            return Ok(Status::Gone);
        }
        let now = sim.session().binary_frame();
        if !input && !self.order_allowed_for_origin(origin, now, checked.house_wide(), checked.units()) {
            return Ok(Status::Refused);
        }
        let Some(commands) = checked.commands(sim, rules) else {
            return Ok(Status::NotFound);
        };
        if input {
            self.input_orders -= 1;
        } else {
            self.record_order_for_origin(origin, now, checked.house_wide(), checked.units());
        }
        let tracked = commands.into_iter().map(|command| {
            let order = command_request(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.interner(),
                sim.session(),
                sim.houses(),
                sim.resolved_terrain(),
                rules,
                &command,
            )
            .map(|request| TrackedOrderCommand {
                source: origin.abi_source(),
                house: view.viewer.house,
                frame: now,
                request,
            });
            QueuedClientCommand { command, order }
        });
        effects.commands.extend(tracked);
        Ok(Status::Ok)
    }

    /// Whether an order from `source` at frame `now` stays within RFC 15.4's
    /// client order limits; forgets what fell out of the window.
    #[cfg(test)]
    fn order_allowed(&mut self, source: Source, now: u32, house_wide: bool, units: &[u64]) -> bool {
        self.order_allowed_for_origin(super::SlotOrigin::of_source(source), now, house_wide, units)
    }

    fn order_allowed_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        now: u32,
        house_wide: bool,
        units: &[u64],
    ) -> bool {
        let unit_orders = self.unit_orders.entry(origin).or_default();
        let house_orders = self.house_orders.entry(origin).or_default();
        // A frame counter that went back (a loaded game) starts over.
        unit_orders.retain(|_, frame| *frame <= now && now - *frame < RATE_WINDOW);
        prune_window(house_orders, now);
        if house_wide {
            house_orders.len() < HOUSE_ORDERS_PER_WINDOW
        } else {
            units.iter().all(|unit| !unit_orders.contains_key(unit))
        }
    }

    #[cfg(test)]
    fn record_order(&mut self, source: Source, now: u32, house_wide: bool, units: &[u64]) {
        self.record_order_for_origin(super::SlotOrigin::of_source(source), now, house_wide, units);
    }

    fn record_order_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        now: u32,
        house_wide: bool,
        units: &[u64],
    ) {
        if house_wide {
            self.house_orders.entry(origin).or_default().push_back(now);
        }
        let unit_orders = self.unit_orders.entry(origin).or_default();
        for &unit in units {
            unit_orders.insert(unit, now);
        }
    }

    /// `client_send_message` (RFC 10 "Communication", 11): `Refused` for
    /// spectators, over 96 bytes, and over 2 a frame or 16 in 15 frames for
    /// this source; otherwise `Command::ModuleMessage` for the command
    /// stream (the engine fills in the sender house).
    #[cfg(test)]
    pub(crate) fn send_message(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        source: Source,
        message_frame: u32,
        data: &[u8],
    ) -> Result<Status, Invalid> {
        let origin = super::SlotOrigin::of_source(source);
        let rules_layer = matches!(origin, super::SlotOrigin::Mod(_)).then_some(0);
        self.send_message_for_origin(
            effects,
            view,
            origin,
            rules_layer,
            message_frame,
            data,
        )
    }

    pub(crate) fn send_message_for_origin(
        &mut self,
        effects: &mut LocalEffects,
        view: &ClientView<'_>,
        origin: super::SlotOrigin,
        rules_layer: Option<u8>,
        message_frame: u32,
        data: &[u8],
    ) -> Result<Status, Invalid> {
        if self.playback {
            return Ok(Status::Refused);
        }
        Ok(self.message_for_origin(effects, view.viewer, message_frame, origin, rules_layer, data))
    }

    #[cfg(test)]
    fn message(
        &mut self,
        effects: &mut LocalEffects,
        viewer: Viewer,
        now: u32,
        source: Source,
        data: &[u8],
    ) -> Status {
        let origin = super::SlotOrigin::of_source(source);
        let rules_layer = matches!(origin, super::SlotOrigin::Mod(_)).then_some(0);
        self.message_for_origin(effects, viewer, now, origin, rules_layer, data)
    }

    /// [`Self::send_message_for_origin`] at frame `now`.
    pub(super) fn message_for_origin(
        &mut self,
        effects: &mut LocalEffects,
        viewer: Viewer,
        now: u32,
        origin: super::SlotOrigin,
        rules_layer: Option<u8>,
        data: &[u8],
    ) -> Status {
        let Some(wire_source) = origin.message_wire_source(rules_layer) else {
            return Status::Refused;
        };
        if viewer.spectator || viewer.house == 0 || data.len() > MAX_MESSAGE_BYTES {
            return Status::Refused;
        }
        if !self.try_message_slot_for_origin(origin, now, || true) {
            return Status::Refused;
        }
        effects.commands.push(QueuedClientCommand {
            command: Command::ModuleMessage {
                source: wire_source,
                data: data.to_vec(),
            },
            order: None,
        });
        Status::Ok
    }

    pub(super) fn try_message_slot(
        &mut self,
        source: Source,
        now: u32,
        send: impl FnOnce() -> bool,
    ) -> bool {
        self.try_message_slot_for_origin(super::SlotOrigin::of_source(source), now, send)
    }

    pub(super) fn try_message_slot_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        now: u32,
        send: impl FnOnce() -> bool,
    ) -> bool {
        let window = self.messages.entry(origin).or_default();
        prune_window(&mut window.sent, now);
        let sent = window.sent.iter().filter(|frame| **frame == now).count();
        if sent >= MESSAGES_PER_FRAME || window.sent.len() >= MESSAGES_PER_WINDOW || !send() {
            return false;
        }
        window.sent.push_back(now);
        true
    }

    /// The frame's `Hotkey`, `SelectionChanged`, `Notify` and `SimEvent`
    /// events for `source`'s module, after what `out` already holds, up to
    /// [`CLIENT_FRAME_EVENTS`] in all; the rest wait for the next frame.
    #[cfg(test)]
    pub(crate) fn take_events(&mut self, source: Source, out: &mut Vec<ClientEvent>) {
        self.take_events_for_origin(super::SlotOrigin::of_source(source), out);
    }

    pub(crate) fn take_events_for_origin(
        &mut self,
        origin: super::SlotOrigin,
        out: &mut Vec<ClientEvent>,
    ) {
        let Some(pending) = self.pending.get_mut(&origin) else {
            return;
        };
        let room = CLIENT_FRAME_EVENTS
            .saturating_sub(out.len())
            .min(pending.len());
        out.extend(pending.drain(..room));
    }

    fn push(&mut self, source: Source, event: ClientEvent) {
        self.push_origin(super::SlotOrigin::of_source(source), event);
    }

    fn push_origin(&mut self, origin: super::SlotOrigin, event: ClientEvent) {
        if !self.active.get(&origin).copied().unwrap_or(false) {
            return;
        }
        let pending = self.pending.entry(origin).or_default();
        if pending.len() >= MAX_PENDING_EVENTS {
            log::warn!("ui.wasm {origin:?}: client event backlog full, event dropped");
            return;
        }
        pending.push_back(event);
    }

    fn push_all(&mut self, event: ClientEvent) {
        let origins: Vec<super::SlotOrigin> = self
            .active
            .iter()
            .filter_map(|(&origin, &on)| on.then_some(origin))
            .collect();
        for origin in origins {
            self.push_origin(origin, event.clone());
        }
    }
}

/// Drops the frames that left the window ending at `now`; all of them when
/// the frame counter went back.
fn prune_window(frames: &mut VecDeque<u32>, now: u32) {
    if frames.back().is_some_and(|last| *last > now) {
        frames.clear();
    }
    while frames
        .front()
        .is_some_and(|first| now - *first >= RATE_WINDOW)
    {
        frames.pop_front();
    }
}

/// A client global reference's payload (kind 6): camera or settings, or
/// the cursor; anything else is invalid.
fn client_global(reference: i64) -> Result<i64, Invalid> {
    let payload = reference & ((1 << 48) - 1);
    if reference >> 48 != REF_KIND_CLIENT_GLOBAL
        || !matches!(payload, CLIENT_CAMERA | CLIENT_SETTINGS | CLIENT_CURSOR)
    {
        return Err(Invalid(format!(
            "{reference:#x} is not a client global reference"
        )));
    }
    Ok(payload)
}

/// `ShowMessage`'s colour: `0xRRGGBB` like `TintColor` (appendix 7.2);
/// 0 keeps the trigger message colour of the player's side.
fn message_rgb(value: i64) -> Result<Option<[f32; 3]>, Invalid> {
    match value {
        0 => Ok(None),
        1..=0xFF_FFFF => Ok(Some(
            [(value >> 16) & 0xFF, (value >> 8) & 0xFF, value & 0xFF].map(|c| c as f32 / 255.0),
        )),
        _ => Err(Invalid(format!("message colour {value:#x}"))),
    }
}

/// An event with no reference, ID or data.
/// The structure tab whose ready building `BeginPlacement` arms: the own
/// house's factory of building TechnoType `id`'s kind holds it complete.
/// `Refused` without such a ready building, `NotFound` for a type that is
/// not a building.
fn ready_building_tab(
    view: &ClientView<'_>,
    id: i32,
) -> Result<crate::ui::sidebar::SidebarTab, Status> {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::production::ProductionCategory;
    use crate::ui::sidebar::SidebarTab;
    let sim = &view.runtime.simulation;
    let rules = &view.runtime.resources.rules;
    let object = usize::try_from(id)
        .ok()
        .and_then(|id| rules.all_objects().nth(id))
        .filter(|object| object.category == ObjectCategory::Building)
        .ok_or(Status::NotFound)?;
    let owner = usize::try_from(view.viewer.house & ((1 << 47) - 1))
        .ok()
        .and_then(|index| sim.houses().order().get(index).copied())
        .ok_or(Status::Refused)?;
    let category = crate::sim::production::category_for_object(object);
    let tab = match category {
        ProductionCategory::Building => SidebarTab::Building,
        ProductionCategory::Defense => SidebarTab::Defense,
        _ => return Err(Status::NotFound),
    };
    let ready = sim
        .production()
        .factories()
        .view(owner, category)
        .and_then(|factory| factory.complete_object())
        .is_some_and(|held| sim.interner().get(&object.id) == Some(held.type_id));
    if ready { Ok(tab) } else { Err(Status::Refused) }
}

fn simple_event(kind: i32) -> ClientEvent {
    ClientEvent {
        kind,
        source: Source::Mod,
        reference: 0,
        id: -1,
        value: 0,
        data: Vec::new(),
    }
}

/// Reads a little-endian `i32` from an `EventRecord` byte slice.
fn record_i32(record: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default())
}

/// Reads a little-endian `i64` from an `EventRecord` byte slice.
fn record_i64(record: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(record[at..at + 8].try_into().unwrap_or_default())
}

/// Maximum Chebyshev cell spread allowed when matching a formation-spread
/// `Commanded` destination back to a pending `client_send_order` entry.
const MAX_SPREAD_CELLS: u16 = 8;

/// Whether two encoded cell references lie within `max_cells` Chebyshev distance.
fn cell_within_spread(expected_ref: i64, actual_ref: i64, max_cells: u16) -> bool {
    let (Ok(Some(Ref::Cell { x: ax, y: ay })), Ok(Some(Ref::Cell { x: bx, y: by }))) =
        (decode_ref(expected_ref), decode_ref(actual_ref))
    else {
        return false;
    };
    ax.abs_diff(bx).max(ay.abs_diff(by)) <= max_cells
}

/// Number of local command slots `try_schedule_command` needs for `command`.
fn required_slots_for_command(command: &Command) -> usize {
    match command {
        Command::SetRally { producer_ids, .. } => producer_ids.len().max(1),
        _ => 1,
    }
}

/// Matches a `Commanded` (`id == PLAYER`) or unit `OrderRefused` record against
/// locally scheduled client-module orders in two passes: exact target match
/// first, then formation-spread cell match within [`MAX_SPREAD_CELLS`].
/// Matching `Commanded` records are tagged with [`command_issuer::CLIENT_MODULE`];
/// matching `OrderRefused` records consume their pending entry without altering `id`.
fn tag_client_sim_events(records: &mut [Vec<u8>], pending: &mut VecDeque<PendingClientOrder>) {
    if pending.is_empty() {
        return;
    }
    let mut matched = vec![false; records.len()];
    for allow_spread in [false, true] {
        for (record, done) in records.iter_mut().zip(&mut matched) {
            if *done {
                continue;
            }
            let kind = record_i32(record, RECORD_KIND);
            let is_commanded =
                kind == EVENT_COMMANDED && record_i32(record, RECORD_ID) == command_issuer::PLAYER;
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
            let pos = pending.iter().position(|entry| {
                entry.actor == subject
                    && entry.command == command
                    && entry.other == other
                    && (entry.min_frame..=entry.max_frame).contains(&frame)
                    && if allow_spread {
                        entry.spreadable && cell_within_spread(entry.cell, cell, MAX_SPREAD_CELLS)
                    } else {
                        entry.cell == cell
                    }
            });
            if let Some(index) = pos {
                pending.remove(index);
                *done = true;
                if is_commanded {
                    record[RECORD_ID..RECORD_ID + 4]
                        .copy_from_slice(&command_issuer::CLIENT_MODULE.to_le_bytes());
                }
            }
        }
    }
}

/// The outbox's events for `viewer` (RFC 10, "Notifications" and
/// "Simulation events"; appendix 4.6), notifications first:
/// - `Notify`: those sent to the viewer's house; a spectator gets those
///   sent to spectators (`to` 0). A replay viewer reads as the player whose
///   view it shows, or as a spectator: whatever its [`Viewer`] says.
/// - `SimEvent`: those of the viewer's house (spectators have none), with
///   `Commanded` records from this client's `client_send_order` tagged
///   [`command_issuer::CLIENT_MODULE`] before `other` is zeroed when
///   `sees(other)` says this player cannot see it.
fn outbox_events(
    outbox: &ClientOutbox,
    viewer: Viewer,
    pending_orders: &mut VecDeque<PendingClientOrder>,
    sees: impl Fn(i64) -> bool,
) -> Vec<ClientEvent> {
    let notify_to = if viewer.spectator { 0 } else { viewer.house };
    let notifies = outbox
        .notifies
        .iter()
        .filter(|notify| notify.to == notify_to && (viewer.spectator || viewer.house != 0))
        .map(|notify| ClientEvent {
            kind: client_event::NOTIFY,
            source: notify.source,
            reference: 0,
            id: notify.id,
            value: 0,
            data: notify.data.clone(),
        });
    let mut records: Vec<Vec<u8>> = outbox
        .sim_events
        .iter()
        .filter(|event| !viewer.spectator && viewer.house != 0 && event.house == viewer.house)
        .map(|event| {
            debug_assert_eq!(event.record.len(), EVENT_RECORD_SIZE);
            event.record.to_vec()
        })
        .collect();
    tag_client_sim_events(&mut records, pending_orders);
    let sim_events = records.into_iter().map(|mut record| {
        let field = RECORD_OTHER..RECORD_OTHER + 8;
        let other = record_i64(&record, RECORD_OTHER);
        if other != 0 && !sees(other) {
            record[field].fill(0);
        }
        ClientEvent {
            data: record,
            ..simple_event(client_event::SIM_EVENT)
        }
    });
    notifies.chain(sim_events).collect()
}

/// Key names (case-insensitive) and their Win32 virtual keys; the first
/// name of a key is the one [`key_text`] writes. Letters, digits and
/// `F1`..`F24` are handled apart.
const KEY_NAMES: &[(&str, u16)] = &[
    ("Backspace", 0x08),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Return", 0x0D),
    ("Pause", 0x13),
    ("Esc", 0x1B),
    ("Escape", 0x1B),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PgUp", 0x21),
    ("PageDown", 0x22),
    ("PgDn", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Ins", 0x2D),
    ("Delete", 0x2E),
    ("Del", 0x2E),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDecimal", 0x6E),
    ("NumDivide", 0x6F),
    (";", 0xBA),
    ("=", 0xBB),
    (",", 0xBC),
    ("-", 0xBD),
    (".", 0xBE),
    ("/", 0xBF),
    ("`", 0xC0),
    ("[", 0xDB),
    ("\\", 0xDC),
    ("]", 0xDD),
    ("'", 0xDE),
];

/// Parses key text: modifiers (`Ctrl` or `Control`, `Alt`, `Shift`, any
/// order, each once) joined to a key name by `+`, ASCII case-insensitive,
/// e.g. `Ctrl+Alt+K`, `Shift+F5`, `Num7`. Returns the encoded key (virtual
/// key | modifier bits); `None` for text that names no key.
pub(crate) fn parse_key(text: &str) -> Option<u16> {
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (key, modifiers) = parts.split_last()?;
    let mut bits = 0u16;
    for modifier in modifiers {
        let bit = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => CTRL_BIT,
            "alt" => ALT_BIT,
            "shift" => SHIFT_BIT,
            _ => return None,
        };
        if bits & bit != 0 {
            return None;
        }
        bits |= bit;
    }
    Some(bits | virtual_key(key)?)
}

/// A key name's virtual key.
fn virtual_key(name: &str) -> Option<u16> {
    let upper = name.to_ascii_uppercase();
    if let [byte] = upper.as_bytes()
        && byte.is_ascii_alphanumeric()
    {
        return Some(u16::from(*byte));
    }
    if let Some(number) = upper.strip_prefix('F').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&number)
        && !upper[1..].starts_with('0')
    {
        return Some(0x6F + number);
    }
    for prefix in ["NUMPAD", "NUM"] {
        if let Some(rest) = upper.strip_prefix(prefix)
            && let [digit @ b'0'..=b'9'] = rest.as_bytes()
        {
            return Some(0x60 + u16::from(digit - b'0'));
        }
    }
    KEY_NAMES
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, vk)| *vk)
}

/// The canonical text of an encoded key (`Ctrl+Alt+Shift+K`), what
/// [`LocalState::key_down`] takes; `None` for a key without a name here.
pub(crate) fn key_text(encoded: u16) -> Option<String> {
    let vk = encoded & 0xFF;
    let name = match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => KEY_NAMES
            .iter()
            .find(|(_, key)| *key == vk)
            .map(|(name, _)| (*name).to_owned())?,
    };
    let mut text = String::new();
    for (bit, modifier) in [
        (CTRL_BIT, "Ctrl+"),
        (ALT_BIT, "Alt+"),
        (SHIFT_BIT, "Shift+"),
    ] {
        if encoded & bit != 0 {
            text.push_str(modifier);
        }
    }
    text.push_str(&name);
    Some(text)
}

/// Applies a call's queued effects to the app: local effects first, in
/// order, then the commands into the local player's command stream, as the
/// player's own input would send them (`input::commands`). A client order
/// the stream does not take (replay playback, locked input, full queue, or
/// missing owner) queues a local `OrderRefused` `SimEvent` for its sender.
pub(crate) fn apply(effects: LocalEffects, ctx: &mut UiModuleCtx<'_>) {
    use crate::app::match_runtime::sim_host::SimWrite;
    for effect in effects.effects {
        match effect {
            LocalEffect::Sound { sound, cell } => {
                let target = match cell {
                    None => crate::sim::world::TriggerSoundTarget::Centered,
                    Some((x, y)) => {
                        let Some([x, y, z]) = cell_coord(ctx.match_state.sim_runtime, x, y) else {
                            continue;
                        };
                        crate::sim::world::TriggerSoundTarget::Coordinate {
                            coordinate: crate::sim::components::DriveCoord { x, y, z },
                            flags: 0,
                        }
                    }
                };
                ctx.match_state.match_audio.sound_events_mut().push(
                    crate::audio::events::GameSoundEvent::TriggerAudio {
                        reference: crate::rules::sound_ini::SoundReference::Index(sound),
                        target,
                    },
                );
            }
            LocalEffect::Speech { event } => {
                crate::app::presentation::sidebar_actions::push_local_eva(
                    ctx.match_state.match_audio,
                    &event,
                );
            }
            LocalEffect::Camera { cell, velocity } => {
                if let Some(coord) = cell_coord(ctx.match_state.sim_runtime, cell.0, cell.1) {
                    let (input, world) = ctx.match_state.camera_mut();
                    crate::app::input::camera::apply_trigger_camera(
                        ctx.platform,
                        ctx.renderer,
                        ctx.frontend.screen,
                        input,
                        world,
                        ctx.settings,
                        coord,
                        velocity,
                    );
                }
            }
            LocalEffect::Select { objects, additive } => {
                let mut sounds = UiSounds::default();
                let mut sel_ctx = ctx.match_state.selection_ctx(
                    ctx.platform,
                    ctx.renderer,
                    ctx.diag,
                    ctx.frontend,
                    ctx.shell_rules,
                    ctx.settings,
                );
                crate::app::input::dispatch::queue_selection_snapshot_command(
                    &mut sel_ctx,
                    &mut sounds,
                    objects,
                    additive,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        ctx.frontend.rules_source,
                        ctx.shell_rules,
                        ctx.match_state.sim_runtime.rules(),
                    ),
                    ctx.process_assets.audio_catalog(),
                    ctx.sfx_player,
                    sounds,
                );
            }
            LocalEffect::Flash { object, frames } => {
                if let Some(runtime) = ctx.match_state.sim_runtime.write_sim(SimWrite::Command) {
                    runtime.simulation.flash_object_locally(object, frames);
                }
            }
            LocalEffect::Message { text, rgb } => {
                let mut sounds = UiSounds::default();
                let mut msg_ctx = ctx.match_state.message_ctx(
                    ctx.platform,
                    ctx.renderer,
                    ctx.diag,
                    ctx.frontend,
                    ctx.shell_rules,
                    ctx.settings,
                );
                crate::app::input::messages::post_module_message(
                    &mut msg_ctx,
                    ctx.strings,
                    &mut sounds,
                    &text,
                    rgb,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        ctx.frontend.rules_source,
                        ctx.shell_rules,
                        ctx.match_state.sim_runtime.rules(),
                    ),
                    ctx.process_assets.audio_catalog(),
                    ctx.sfx_player,
                    sounds,
                );
            }
            LocalEffect::BeginPlacement { tab } => {
                let mut sounds = UiSounds::default();
                crate::app::presentation::sidebar_actions::place_ready_building_for_tab(
                    ctx.platform,
                    ctx.renderer,
                    ctx.diag,
                    ctx.frontend,
                    &mut ctx.match_state,
                    ctx.shell_rules,
                    ctx.strings,
                    &mut sounds,
                    ctx.settings,
                    tab,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        ctx.frontend.rules_source,
                        ctx.shell_rules,
                        ctx.match_state.sim_runtime.rules(),
                    ),
                    ctx.process_assets.audio_catalog(),
                    ctx.sfx_player,
                    sounds,
                );
            }
        }
    }
    if effects.commands.is_empty() {
        return;
    }
    let owner = crate::app::input::commands::preferred_command_owner(ctx.match_state.sim_runtime);
    for queued in effects.commands {
        let required_slots = required_slots_for_command(&queued.command);
        let scheduled = owner
            .as_deref()
            .and_then(|owner| ctx.match_state.try_schedule_command(owner, queued.command));
        match (scheduled, queued.order) {
            (Some(_), Some(tracked)) => {
                let max_frame = u32::try_from(crate::app::input::commands::command_executed_by(
                    ctx.match_state.sim_runtime,
                    ctx.match_state.live_network,
                    u64::from(tracked.frame),
                ))
                .unwrap_or(u32::MAX);
                if let Some(ui) = ctx.match_state.ui_modules.as_mut() {
                    ui.local.record_scheduled_order(tracked, max_frame);
                }
            }
            (None, Some(tracked)) => {
                log::debug!("ui.wasm: a module's command did not enter the command stream");
                let rate_limited = owner.is_some()
                    && ctx.match_state.sim_runtime.runtime().is_some_and(|r| {
                        let has_local_source = !r
                            .simulation
                            .session()
                            .execution_topology()
                            .is_lockstep()
                            || r.simulation.control_projection().local_command_house().is_some();
                        has_local_source
                            && r.simulation.available_local_command_slots() < required_slots
                    });
                let reason = if rate_limited {
                    refuse_reason::RATE_LIMITED
                } else {
                    refuse_reason::OTHER
                };
                if let Some(ui) = ctx.match_state.ui_modules.as_mut() {
                    ui.local.push_dropped_order_refusal(&tracked, reason);
                }
            }
            (None, None) => {
                log::debug!("ui.wasm: a module's command did not enter the command stream");
            }
            (Some(_), None) => {}
        }
    }
}

/// A cell's centre as trigger actions 48 and 112 resolve it (ground, or a
/// bridge deck): `Simulation::trigger_cell_coord`.
fn cell_coord(sim_runtime: &SimHost, x: u16, y: u16) -> Option<[i32; 3]> {
    let runtime = sim_runtime.runtime()?;
    let cell = (i16::try_from(x).ok()?, i16::try_from(y).ok()?);
    runtime.simulation.trigger_cell_coord(cell)
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::sim::ext_modules::{ClientNotify, ClientSimEvent};

    fn player(house: i64) -> Viewer {
        Viewer {
            house,
            spectator: false,
            sees_whole_map: false,
        }
    }

    const SPECTATOR: Viewer = Viewer {
        house: 0,
        spectator: true,
        sees_whole_map: true,
    };

    #[test]
    fn key_text_parses_in_any_case_and_order_and_round_trips() {
        let k = parse_key("Ctrl+Alt+K").unwrap();
        assert_eq!(k, CTRL_BIT | ALT_BIT | 0x4B);
        assert_eq!(parse_key("alt + control + k"), Some(k));
        assert_eq!(key_text(k).as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(parse_key("Shift+F5"), Some(SHIFT_BIT | 0x74));
        assert_eq!(parse_key("F24"), Some(0x87));
        assert_eq!(parse_key("Num7"), Some(0x67));
        assert_eq!(parse_key("numpad0"), Some(0x60));
        assert_eq!(parse_key("PgUp"), Some(0x21));
        assert_eq!(key_text(0x21).as_deref(), Some("PageUp"));
        assert_eq!(parse_key("Ctrl+;"), Some(CTRL_BIT | 0xBA));
        for text in [
            "",
            "Ctrl+",
            "Ctrl+Ctrl+K",
            "Hyper+K",
            "F0",
            "F25",
            "F01",
            "KK",
            "Ctrl++",
        ] {
            assert_eq!(parse_key(text), None, "{text:?}");
        }
        for vk in (0x30..=0x39)
            .chain(0x41..=0x5A)
            .chain(0x60..=0x69)
            .chain(0x70..=0x87)
        {
            let encoded = vk | SHIFT_BIT;
            assert_eq!(parse_key(&key_text(encoded).unwrap()), Some(encoded));
        }
    }

    #[test]
    fn selection_changes_raise_one_event_per_change() {
        let mut local = LocalState::new();
        local.observe_selection(&[]);
        local.observe_selection(&[3, 1]);
        local.observe_selection(&[1, 3]);
        local.observe_selection(&[1]);
        let mut events = Vec::new();
        local.take_events(Source::Map, &mut events);
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|e| e.kind == client_event::SELECTION_CHANGED)
        );
    }

    /// A batch lets one order per own click (counted by the tree) and per
    /// distinct hotkey key go as input; the grant ends with the batch.
    #[test]
    fn input_events_grant_one_order_each() {
        let mut local = LocalState::new();
        // Two hotkey names on one key give one order.
        assert_eq!(
            local.register_hotkey(Source::Mod, "a", "Ctrl+Alt+K"),
            Ok(Status::Ok)
        );
        assert_eq!(
            local.register_hotkey(Source::Mod, "b", "Ctrl+Alt+K"),
            Ok(Status::Ok)
        );
        let hotkey = |id| ClientEvent {
            id,
            ..simple_event(client_event::HOTKEY)
        };
        local.begin_input(
            Source::Mod,
            &[
                hotkey(0),
                hotkey(1),
                simple_event(client_event::SELECTION_CHANGED),
            ],
            2,
        );
        assert_eq!(local.input_orders, 3);
        local.end_input();
        assert_eq!(local.input_orders, 0);
    }

    #[test]
    fn flight_orders_share_the_mod_budget_and_retry_whole_groups() {
        use crate::app::input::state::FlightOrders;
        for count in [1u64, 23, 46, 47, 540] {
            let mut local = LocalState::new();
            let mut effects = LocalEffects::default();
            let mut orders = FlightOrders::default();
            let jets: Vec<_> = (1..=count).collect();
            orders.enqueue("Pilot", &jets, 2);
            let mut received = Vec::new();
            for tick in 0..80u32 {
                if tick < 8 {
                    // A burst of Treasury orders fills the same mod window.
                    for _ in 0..2 {
                        assert_eq!(
                            local.message(&mut effects, player(7), tick, Source::Mod, &[1]),
                            Status::Ok
                        );
                    }
                }
                for _ in 0..2 {
                    orders.issue("Pilot", tick, |data| {
                        local.try_message_slot(Source::Mod, tick, || {
                            assert!(tick >= 15);
                            assert!(data.len() <= MAX_MESSAGE_BYTES);
                            assert_eq!(&data[..2], &[b'F', 2]);
                            for id in data[2..].chunks_exact(4) {
                                let serial = u32::from_le_bytes(id.try_into().unwrap());
                                received.push(u64::from(serial));
                            }
                            true
                        })
                    });
                }
            }
            assert_eq!(received, jets);
            assert!(!orders.pending());
        }
    }

    #[test]
    fn flight_orders_wait_for_separate_lan_transfers() {
        use crate::app::input::state::FlightOrders;
        use std::num::NonZeroU8;

        for cadence in [5u8, 10] {
            let mut orders = FlightOrders::default();
            let mut local = LocalState::new();
            let mut effects = LocalEffects::default();
            let mut transfers = Vec::new();
            orders.enqueue("Pilot", &(1..=47).collect::<Vec<_>>(), 1);
            for tick in 1..=32 {
                let frame = super::super::transfer_frame(tick, NonZeroU8::new(cadence));
                if tick == 1 {
                    assert_eq!(
                        local.message(&mut effects, player(7), frame, Source::Mod, &[1]),
                        Status::Ok
                    );
                }
                orders.issue("Pilot", frame, |data| {
                    local.try_message_slot(Source::Mod, frame, || {
                        transfers.push((frame, (data.len() - 2) / 4));
                        true
                    })
                });
                if tick == 2 {
                    assert_eq!(
                        local.message(&mut effects, player(7), frame, Source::Mod, &[1]),
                        Status::Refused
                    );
                }
            }
            let n = u32::from(cadence);
            assert_eq!(transfers, [(n, 23), (2 * n, 23), (3 * n, 1)]);
        }
    }

    #[test]
    fn pending_flight_orders_keep_recall_separate_and_do_not_change_owners() {
        use crate::app::input::state::FlightOrders;
        let mut orders = FlightOrders::default();
        orders.enqueue("Pilot", &[11], 0);
        orders.issue("Pilot", 1, |_| false);
        orders.enqueue("Pilot", &[11], 3);
        orders.enqueue("Pilot", &[11], 2);
        let mut submitted = Vec::new();
        for tick in [1, 1, 2] {
            orders.issue("Pilot", tick, |data| {
                submitted.push((tick, data[1]));
                true
            });
        }
        assert_eq!(submitted, [(1, 3), (2, 2)]);
        orders.enqueue("Pilot", &[11], 3);
        orders.issue("Someone else", 3, |_| panic!("owner changed"));
        assert!(!orders.pending());
    }

    #[test]
    fn messages_keep_size_and_rate_limits() {
        let mut local = LocalState::new();
        let mut effects = LocalEffects::default();
        let me = player(7);
        let mut send = |local: &mut LocalState, frame, source, len| {
            local.message(&mut effects, me, frame, source, &vec![1; len])
        };
        assert_eq!(send(&mut local, 10, Source::Mod, 97), Status::Refused);
        assert_eq!(send(&mut local, 10, Source::Mod, 96), Status::Ok);
        assert_eq!(send(&mut local, 10, Source::Mod, 0), Status::Ok);
        assert_eq!(send(&mut local, 10, Source::Mod, 1), Status::Refused);
        // The map's own count.
        assert_eq!(send(&mut local, 10, Source::Map, 1), Status::Ok);
        // 16 in any 15 frames: 2 at 10, then 2 a frame from 11.
        for frame in 11..18 {
            assert_eq!(send(&mut local, frame, Source::Mod, 1), Status::Ok);
            assert_eq!(send(&mut local, frame, Source::Mod, 1), Status::Ok);
        }
        assert_eq!(send(&mut local, 18, Source::Mod, 1), Status::Refused);
        assert_eq!(send(&mut local, 24, Source::Mod, 1), Status::Refused);
        // Frame 10's two leave the window at 25.
        assert_eq!(send(&mut local, 25, Source::Mod, 1), Status::Ok);
        assert_eq!(send(&mut local, 25, Source::Mod, 1), Status::Ok);
        assert_eq!(send(&mut local, 25, Source::Mod, 1), Status::Refused);
        drop(send);
        assert_eq!(
            local.message(&mut effects, SPECTATOR, 40, Source::Mod, &[1]),
            Status::Refused
        );
        assert_eq!(effects.commands.len(), 2 + 1 + 14 + 2);
        assert!(matches!(
            &effects.commands[2].command,
            Command::ModuleMessage { source: 1, data } if data == &[1]
        ));
        assert!(effects.commands[2].order.is_none());
    }

    #[test]
    fn orders_keep_unit_and_house_limits() {
        let mut local = LocalState::new();
        let send = |local: &mut LocalState, source, now, house_wide, units: &[u64]| {
            let allowed = local.order_allowed(source, now, house_wide, units);
            if allowed {
                local.record_order(source, now, house_wide, units);
            }
            allowed
        };
        assert!(send(&mut local, Source::Mod, 100, false, &[1, 2]));
        assert!(!send(&mut local, Source::Mod, 100, false, &[2, 3]));
        assert!(send(&mut local, Source::Mod, 100, false, &[3]));
        assert!(!send(&mut local, Source::Mod, 114, false, &[1]));
        assert!(send(&mut local, Source::Mod, 115, false, &[1]));
        for _ in 0..HOUSE_ORDERS_PER_WINDOW {
            assert!(send(&mut local, Source::Mod, 120, true, &[]));
        }
        assert!(!send(&mut local, Source::Mod, 134, true, &[]));
        assert!(send(&mut local, Source::Mod, 135, true, &[]));
        // A loaded game's earlier frame starts the windows over.
        assert!(send(&mut local, Source::Mod, 5, false, &[1]));
        assert!(send(&mut local, Source::Mod, 5, true, &[]));
    }

    #[test]
    fn order_rate_limits_are_isolated_per_source() {
        let mut local = LocalState::new();
        let send = |local: &mut LocalState, source, now, house_wide, units: &[u64]| {
            let allowed = local.order_allowed(source, now, house_wide, units);
            if allowed {
                local.record_order(source, now, house_wide, units);
            }
            allowed
        };
        // Player co-pilot exhausts its entire 4/15-frame house budget and unit 7's cooldown.
        for _ in 0..HOUSE_ORDERS_PER_WINDOW {
            assert!(send(&mut local, Source::Player, 200, true, &[]));
        }
        assert!(!send(&mut local, Source::Player, 200, true, &[]));
        assert!(send(&mut local, Source::Player, 200, false, &[7]));
        assert!(!send(&mut local, Source::Player, 200, false, &[7]));

        // Mod and Map keep their own independent house-wide and per-unit budgets.
        for source in [Source::Mod, Source::Map] {
            for _ in 0..HOUSE_ORDERS_PER_WINDOW {
                assert!(send(&mut local, source, 200, true, &[]));
            }
            assert!(!send(&mut local, source, 200, true, &[]));
            assert!(send(&mut local, source, 200, false, &[7]));
            assert!(!send(&mut local, source, 200, false, &[7]));
        }
    }

    fn record(house: i64, other: i64) -> ClientSimEvent {
        let mut record = [0u8; 120];
        record[4..8].copy_from_slice(&7i32.to_le_bytes());
        record[32..40].copy_from_slice(&other.to_le_bytes());
        ClientSimEvent { house, record }
    }

    fn notify(to: i64, id: i32) -> ClientNotify {
        ClientNotify {
            to,
            source: Source::Map,
            id,
            data: vec![id as u8],
        }
    }

    #[test]
    fn outbox_reaches_only_its_player_and_hides_unseen_others() {
        let outbox = ClientOutbox {
            notifies: vec![notify(5, 1), notify(6, 2), notify(0, 3)],
            sim_events: vec![record(5, 40), record(5, 41), record(6, 42), record(5, 0)],
        };
        let sees = |handle: i64| handle == 40;
        let mut pending = VecDeque::new();
        let events = outbox_events(&outbox, player(5), &mut pending, sees);
        let notifies: Vec<_> = events
            .iter()
            .filter(|e| e.kind == client_event::NOTIFY)
            .map(|e| (e.id, e.source, e.data.clone()))
            .collect();
        assert_eq!(notifies, vec![(1, Source::Map, vec![1])]);
        let others: Vec<i64> = events
            .iter()
            .filter(|e| e.kind == client_event::SIM_EVENT)
            .map(|e| {
                assert_eq!(e.data.len(), 120);
                assert_eq!(e.data[4], 7);
                i64::from_le_bytes(e.data[32..40].try_into().unwrap())
            })
            .collect();
        assert_eq!(others, vec![40, 0, 0]);

        let events = outbox_events(&outbox, SPECTATOR, &mut pending, |_| true);
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].kind, events[0].id), (client_event::NOTIFY, 3));
    }

    #[test]
    fn event_record_offsets_match_abi_layout() {
        let record = EventRecord {
            kind: 1016,
            subject: 0x1122_3344_5566,
            other: 0x2233_4455_6677,
            cell: 0x3344_5566_7788,
            value: 26,
            id: 2,
            frame: 420,
            ..EventRecord::empty(1016)
        };
        let bytes = record.to_bytes();
        assert_eq!(bytes.len(), EVENT_RECORD_SIZE);
        assert_eq!(record_i32(&bytes, RECORD_KIND), 1016);
        assert_eq!(record_i64(&bytes, RECORD_SUBJECT), 0x1122_3344_5566);
        assert_eq!(record_i64(&bytes, RECORD_OTHER), 0x2233_4455_6677);
        assert_eq!(record_i64(&bytes, RECORD_CELL), 0x3344_5566_7788);
        assert_eq!(record_i64(&bytes, RECORD_VALUE), 26);
        assert_eq!(record_i32(&bytes, RECORD_ID), 2);
        assert_eq!(record_i32(&bytes, RECORD_FRAME), 420);
    }

    fn sim_event_bytes(record: EventRecord, house: i64) -> ClientSimEvent {
        ClientSimEvent {
            house,
            record: record.to_bytes(),
        }
    }

    #[test]
    fn commanded_issuer_tags_client_orders_handles_spread_and_preserves_player_and_sim() {
        let house = 5;
        let mut local = LocalState::new();
        // Client module schedules a Move(10, 10) for units 101 & 102, and an Attack(900) for 103.
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house,
                frame: 50,
                request: CommandRequest {
                    number: 0,
                    actors: vec![101, 102],
                    other: 0,
                    cell: Some((10, 10)),
                    id: -1,
                },
            },
            140,
        );
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house,
                frame: 50,
                request: CommandRequest {
                    number: 3,
                    actors: vec![103],
                    other: 900,
                    cell: None,
                    id: -1,
                },
            },
            140,
        );
        let mk_cmd = |subject: i64, cmd: i64, other: i64, cell: i64, id: i32, frame: i32| {
            sim_event_bytes(
                EventRecord {
                    subject,
                    other,
                    house,
                    cell,
                    value: cmd,
                    id,
                    frame,
                    ..EventRecord::empty(EVENT_COMMANDED)
                },
                house,
            )
        };
        let outbox = ClientOutbox {
            notifies: Vec::new(),
            sim_events: vec![
                // Human orders unit 101 to (50, 50) in the same frame as the module's Move(10, 10):
                // Pass 1 matches (10, 10) exactly, so human's (50, 50) stays PLAYER (0).
                mk_cmd(101, 0, 0, client_cell_ref(50, 50), command_issuer::PLAYER, 51),
                mk_cmd(101, 0, 0, client_cell_ref(10, 10), command_issuer::PLAYER, 51),
                // Unit 102's Move was formation-spread to (11, 10): Pass 2 matches spreadable.
                mk_cmd(102, 0, 0, client_cell_ref(11, 10), command_issuer::PLAYER, 51),
                // Unit 103's Attack on unseen enemy 900 matches before fog hides `other`.
                mk_cmd(103, 3, 900, 0, command_issuer::PLAYER, 51),
                // A simulation/bot module command arrives with SIM_MODULE (2) and stays 2.
                mk_cmd(104, 0, 0, client_cell_ref(10, 10), command_issuer::SIM_MODULE, 51),
            ],
        };
        // Enemy 900 is now in fog (`sees` returns false).
        let events = outbox_events(&outbox, player(house), &mut local.pending_client_orders, |_| {
            false
        });
        let got: Vec<(i64, i64, i32)> = events
            .iter()
            .map(|e| {
                (
                    record_i64(&e.data, RECORD_SUBJECT),
                    record_i64(&e.data, RECORD_OTHER),
                    record_i32(&e.data, RECORD_ID),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (101, 0, command_issuer::PLAYER),
                (101, 0, command_issuer::CLIENT_MODULE),
                (102, 0, command_issuer::CLIENT_MODULE),
                (103, 0, command_issuer::CLIENT_MODULE),
                (104, 0, command_issuer::SIM_MODULE),
            ]
        );
        assert!(local.pending_client_orders.is_empty());
    }

    #[test]
    fn order_refused_consumes_pending_client_order_so_next_player_order_stays_player() {
        let house = 5;
        let mut local = LocalState::new();
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house,
                frame: 80,
                request: CommandRequest {
                    number: 2,
                    actors: vec![77],
                    other: 0,
                    cell: None,
                    id: -1,
                },
            },
            170,
        );
        let outbox = ClientOutbox {
            notifies: Vec::new(),
            sim_events: vec![
                sim_event_bytes(
                    EventRecord {
                        subject: 77,
                        house,
                        value: 2,
                        value2: refuse_reason::OTHER,
                        id: -1,
                        frame: 81,
                        ..EventRecord::empty(EVENT_ORDER_REFUSED)
                    },
                    house,
                ),
                sim_event_bytes(
                    EventRecord {
                        subject: 77,
                        house,
                        value: 2,
                        id: command_issuer::PLAYER,
                        frame: 82,
                        ..EventRecord::empty(EVENT_COMMANDED)
                    },
                    house,
                ),
            ],
        };
        let events = outbox_events(&outbox, player(house), &mut local.pending_client_orders, |_| {
            true
        });
        assert_eq!(record_i32(&events[0].data, RECORD_KIND), EVENT_ORDER_REFUSED);
        assert_eq!(record_i32(&events[0].data, RECORD_ID), -1);
        assert_eq!(record_i32(&events[1].data, RECORD_KIND), EVENT_COMMANDED);
        assert_eq!(
            record_i32(&events[1].data, RECORD_ID),
            command_issuer::PLAYER
        );
    }

    #[test]
    fn dropped_client_orders_queue_order_refused_for_unit_and_house_orders() {
        let house = 5;
        let mut local = LocalState::new();
        // Unit order (two units) dropped due to backpressure -> two unit OrderRefused events.
        local.push_dropped_order_refusal(
            &TrackedOrderCommand {
                source: Source::Mod,
                house,
                frame: 200,
                request: CommandRequest {
                    number: 0,
                    actors: vec![11, 12],
                    other: 0,
                    cell: Some((4, 9)),
                    id: -1,
                },
            },
            refuse_reason::RATE_LIMITED,
        );
        // House-wide order (production) dropped -> one OrderRefused with subject 0 and type id.
        local.push_dropped_order_refusal(
            &TrackedOrderCommand {
                source: Source::Map,
                house,
                frame: 201,
                request: CommandRequest {
                    number: 9,
                    actors: Vec::new(),
                    other: 0,
                    cell: None,
                    id: 42,
                },
            },
            refuse_reason::OTHER,
        );

        let mut mod_events = Vec::new();
        local.take_events(Source::Mod, &mut mod_events);
        assert_eq!(mod_events.len(), 2);
        for (event, expected_unit) in mod_events.iter().zip([11i64, 12]) {
            assert_eq!(event.kind, client_event::SIM_EVENT);
            assert_eq!(record_i32(&event.data, RECORD_KIND), EVENT_ORDER_REFUSED);
            assert_eq!(record_i64(&event.data, RECORD_SUBJECT), expected_unit);
            assert_eq!(record_i64(&event.data, RECORD_CELL), client_cell_ref(4, 9));
            assert_eq!(record_i64(&event.data, RECORD_VALUE), 0);
            assert_eq!(
                i64::from_le_bytes(event.data[80..88].try_into().unwrap()),
                refuse_reason::RATE_LIMITED
            );
            assert_eq!(record_i32(&event.data, RECORD_ID), -1);
            assert_eq!(record_i32(&event.data, RECORD_FRAME), 200);
        }

        let mut map_events = Vec::new();
        local.take_events(Source::Map, &mut map_events);
        assert_eq!(map_events.len(), 1);
        assert_eq!(record_i32(&map_events[0].data, RECORD_KIND), EVENT_ORDER_REFUSED);
        assert_eq!(record_i64(&map_events[0].data, RECORD_SUBJECT), 0);
        assert_eq!(record_i64(&map_events[0].data, RECORD_VALUE), 9);
        assert_eq!(
            i64::from_le_bytes(map_events[0].data[80..88].try_into().unwrap()),
            refuse_reason::OTHER
        );
        assert_eq!(record_i32(&map_events[0].data, RECORD_ID), 42);
        assert_eq!(record_i32(&map_events[0].data, RECORD_FRAME), 201);
    }

    #[test]
    fn unload_wire_commands_are_not_tracked_and_spread_matching_is_radius_bounded() {
        let house = 5;
        let mut local = LocalState::new();
        // DeployMcv (6), UnloadPassengers (16), ToggleInfantryDeploy (20) encode to
        // MegaMission(Unload) which raises no Commanded; they must not leave pending
        // entries that could mislabel a later player D-key DeployMcv.
        for number in [6, 16, 20] {
            local.record_scheduled_order(
                TrackedOrderCommand {
                    source: Source::Mod,
                    house,
                    frame: 50,
                    request: CommandRequest {
                        number,
                        actors: vec![10],
                        other: 0,
                        cell: None,
                        id: -1,
                    },
                },
                140,
            );
        }
        assert!(local.pending_client_orders.is_empty());

        // Move to (20, 20) can match a spread destination within MAX_SPREAD_CELLS (<= 8)
        // but must not match a distant manual click at (40, 20).
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house,
                frame: 60,
                request: CommandRequest {
                    number: 0,
                    actors: vec![20],
                    other: 0,
                    cell: Some((20, 20)),
                    id: -1,
                },
            },
            150,
        );
        let outbox = ClientOutbox {
            notifies: Vec::new(),
            sim_events: vec![
                sim_event_bytes(
                    EventRecord {
                        subject: 20,
                        house,
                        cell: client_cell_ref(40, 20),
                        value: 0,
                        id: command_issuer::PLAYER,
                        frame: 62,
                        ..EventRecord::empty(EVENT_COMMANDED)
                    },
                    house,
                ),
                sim_event_bytes(
                    EventRecord {
                        subject: 20,
                        house,
                        cell: client_cell_ref(24, 22),
                        value: 0,
                        id: command_issuer::PLAYER,
                        frame: 62,
                        ..EventRecord::empty(EVENT_COMMANDED)
                    },
                    house,
                ),
            ],
        };
        let events = outbox_events(&outbox, player(house), &mut local.pending_client_orders, |_| {
            true
        });
        assert_eq!(
            record_i32(&events[0].data, RECORD_ID),
            command_issuer::PLAYER,
            "distant move outside formation radius stays Player"
        );
        assert_eq!(
            record_i32(&events[1].data, RECORD_ID),
            command_issuer::CLIENT_MODULE,
            "nearby spread move within radius tags ClientModule"
        );
        assert!(local.pending_client_orders.is_empty());
    }

    #[test]
    fn pending_orders_clear_on_frame_rewind_and_required_slots_counts_set_rally_producers() {
        let mut local = LocalState::new();
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house: 5,
                frame: 100,
                request: CommandRequest {
                    number: 0,
                    actors: vec![1],
                    other: 0,
                    cell: Some((5, 5)),
                    id: -1,
                },
            },
            190,
        );
        assert_eq!(local.pending_client_orders.len(), 1);
        // Frame rewind (e.g. save load to earlier frame 10) clears prior pending entries.
        local.record_scheduled_order(
            TrackedOrderCommand {
                source: Source::Mod,
                house: 5,
                frame: 10,
                request: CommandRequest {
                    number: 0,
                    actors: vec![2],
                    other: 0,
                    cell: Some((6, 6)),
                    id: -1,
                },
            },
            100,
        );
        assert_eq!(local.pending_client_orders.len(), 1);
        assert_eq!(local.pending_client_orders[0].actor, 2);

        // SetRally reserves one command slot per producer; single commands reserve 1.
        assert_eq!(
            required_slots_for_command(&Command::SetRally {
                producer_ids: vec![1, 2, 3],
                rx: 4,
                ry: 5,
            }),
            3
        );
        assert_eq!(
            required_slots_for_command(&Command::SetRally {
                producer_ids: Vec::new(),
                rx: 4,
                ry: 5,
            }),
            1
        );
        assert_eq!(
            required_slots_for_command(&Command::Move {
                entity_id: 1,
                target_rx: 4,
                target_ry: 5,
            }),
            1
        );
    }

    #[test]
    fn inactive_and_deactivated_sources_drop_events_without_backlog() {
        use super::super::SlotOrigin;
        let mut local = LocalState::new();
        local.set_active_sources([true, false, false]);
        local.observe_selection(&[1]);
        assert_eq!(local.pending.get(&SlotOrigin::Mod(0)).map_or(0, VecDeque::len), 1);
        assert!(local.pending.get(&SlotOrigin::Map).is_none_or(VecDeque::is_empty));
        assert!(local.pending.get(&SlotOrigin::Player).is_none_or(VecDeque::is_empty));

        // Deactivating a previously active source clears its pending queue
        // and drops future events.
        local.deactivate(Source::Mod);
        assert!(local.pending.get(&SlotOrigin::Mod(0)).is_none_or(VecDeque::is_empty));
        local.observe_selection(&[1, 2]);
        assert!(local.pending.get(&SlotOrigin::Mod(0)).is_none_or(VecDeque::is_empty));
    }

    #[test]
    fn deactivated_source_releases_hotkeys_so_key_down_no_longer_consumes_them() {
        use super::super::SlotOrigin;
        let mut local = LocalState::new();
        assert_eq!(
            local.register_hotkey(Source::Player, "cp_toggle", "Ctrl+Alt+K"),
            Ok(Status::Ok)
        );
        assert_eq!(
            local.register_hotkey(Source::Mod, "mod_action", "Ctrl+Alt+J"),
            Ok(Status::Ok)
        );
        assert!(local.key_down("Ctrl+Alt+K"));
        assert_eq!(local.pending.get(&SlotOrigin::Player).map_or(0, VecDeque::len), 1);

        local.deactivate(Source::Player);
        assert!(local.pending.get(&SlotOrigin::Player).is_none_or(VecDeque::is_empty));
        assert_eq!(local.hotkey_id(Source::Player, "cp_toggle"), (-1, Status::NotFound));
        assert!(
            !local.key_down("Ctrl+Alt+K"),
            "deactivated source's hotkeys must not continue swallowing keys"
        );
        assert!(local.pending.get(&SlotOrigin::Player).is_none_or(VecDeque::is_empty));
        // Other active sources keep their hotkeys intact.
        assert!(local.key_down("Ctrl+Alt+J"));
        assert_eq!(local.pending.get(&SlotOrigin::Mod(0)).map_or(0, VecDeque::len), 1);
    }

    #[test]
    fn message_colours_are_rgb() {
        assert_eq!(message_rgb(0), Ok(None));
        assert_eq!(message_rgb(0xFF0000), Ok(Some([1.0, 0.0, 0.0])));
        assert!(message_rgb(0x100_0000).is_err());
        assert!(message_rgb(-1).is_err());
    }
}
