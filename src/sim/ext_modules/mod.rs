//! Wasm extension modules in the simulation ([RFC 0001](../../docs/en/rfcs/0001-wasm-extension-modules.md)).
//!
//! Minimal first step. A loaded `rules.wasm` runs in the module phase, which
//! sits at the end of the Triggers step (open question 8), mod first, then
//! map:
//! - `on_scenario_start` once on its first phase;
//! - `on_frame` every frame.
//!
//! Each call gets a whole operation budget. What the frame has used only
//! decides whether another call starts, so a busy frame defers work instead
//! of stopping the module. A fault disables only that module, on every
//! machine in the same frame. The host offers:
//! - Red Alert 2 local and global variables, through the trigger runtime's
//!   own writer;
//! - the module's own random stream;
//! - the log;
//! - names of TechnoTypes, countries and properties (`lookup`, `name_of`);
//! - reads of the object, house and type properties [`Host::get`] lists
//!   ([`props`]), viewpoint properties in filter clauses and queries, and
//!   `find` over objects and houses;
//! - modifiers on objects ([`modifiers`]) and the variables modules declare
//!   in `vera.vars` ([`vars`]);
//! - writes of `Health`, `Owner`, `Rank`, `Mission`, `Ammo` and `Online`
//!   through their owners ([`writes`]);
//! - runtime triggers and `on_events` delivery ([`triggers`]), and
//!   decisions through `on_decide` ([`decide`]);
//! - names of weapons, warheads, TeamTypes and action kinds;
//! - the `action` import ([`actions`]): atomic actions and stock trigger
//!   actions through their owners, for direct calls and trigger actions;
//! - cell and global properties and `find` over cells ([`cells`]);
//! - superweapon properties and `find` over superweapons ([`supers`]);
//! - house orders for computer houses ([`orders`]);
//! - client messages for `on_message` ([`messages`]), notifications
//!   (`send_notify`) and forwarded simulation events for client modules
//!   ([`client_outbox`]);
//! - `rules_get`, and `rules_set` and `on_rules` while the rules are
//!   processed ([`rules`]).
//!
//! Modules come from the selected mod's folder and the map's
//! `[VeraWasmRulesPack]`, under the mod's `[VeraWasm]` policy
//! ([`PreparedExtModules`]). A module that exports `on_rules` runs
//! `vera_init` and `on_rules` while the rules are processed; the others run
//! `vera_init` when they join the simulation
//! ([`Simulation::install_scenario_ext_modules`]).
//! Saves carry each module's bytes, memory pages that are not all zero,
//! mutable globals, random stream and status. A load puts them back
//! ([`Simulation::restore_ext_modules`]) without running module code. The
//! presentation copy carries no modules (RFC 15.1, item 8). The state hash
//! and the multiplayer frame checksum read a module's memory through its
//! page digests, refreshed a fifteenth at a time ([`PageDigests`]).
//!
//! Residuals before this leaves preview:
//! - The in-game notices of a stopped module and of a map's ignored
//!   `Wasm.Tags` are English only.
//! - House and superweapon references use provisional encodings
//!   ([`house_ref`], [`super_ref`]); the RFC puts both on the objects'
//!   creation counter (see there).
//! - TechnoType IDs are the rules' registry handles (`TypeHandle`), found by
//!   name; a type whose ID two categories share reads as the first.
//! - `set` writes `Health` (1 up to the type's Strength; a write of 0 or
//!   less, which would kill without credit, answers `Refused`), `Owner`
//!   (through ChangeOwner, as the stock change-house action does), `Rank`,
//!   `Mission` (ordered as a player's order), `Ammo` and a building's
//!   `Online` ([`writes`]). Other readable properties refuse.
//! - The modifiable properties [`modifiers`] wires take modifiers; other
//!   modifiable properties answer `Unsupported`, and houses take none.

use std::any::Any;
use std::hash::{Hash, Hasher};

use vera20k_wasm_ext::decide::{EVENT_DEFEAT, EVENT_PRODUCTION_ALLOWED};
use vera20k_wasm_ext::{
    ActionParams, Area, ClauseSubject, Export, Fault, FindPage, Invalid, MAX_NOTIFIES_PER_FRAME,
    NAME_ACTION_KIND, NAME_ANIM, NAME_COUNTRY, NAME_MODULE_EVENT, NAME_NOTIFY,
    NAME_PARTICLE_SYSTEM, NAME_PROJECTILE, NAME_PROPERTY, NAME_STRING, NAME_SUPER_WEAPON,
    NAME_TEAM_TYPE, NAME_TECHNO_TYPE, NAME_VARIABLE, NAME_VOXEL_ANIM, NAME_WARHEAD, NAME_WEAPON,
    Order, Query, SCOPE_CELLS, SCOPE_HOUSES, SCOPE_MODIFIERS, SCOPE_OBJECTS, SCOPE_PROJECTILES,
    SCOPE_SUPER_WEAPONS, SCOPE_TYPES, SimHost, SimModule, Status, TABLE_ACTION, TABLE_NAME_KIND,
    TABLE_PROPERTY, TABLE_SCOPE, property_name,
};

// Re-export pure state types and submodules from `vera20k-sim::sim::ext_state`.
pub use crate::sim::ext_state::{
    BOT_FRAME_BUDGET, BotHelp, ClientNotify, ClientOutbox, ClientSimEvent, DecideAsk, Decided,
    DynHasher, ExtDriverVTable, ExtModules, ExtRuntimeBackend, ExtRuntimeSlot, FIRST_DECLARED_VAR,
    FRAME_BUDGET, HOUSE_REF_BIT, LOG_KEPT, MAP_FRAME_BUDGET, MAX_ORDERS_PER_FRAME,
    MAX_UNITS_PER_FRAME, MIN_BUDGET, MODULE_HANDLE_BIT, Modifier, ModifierOp, ModifierStore,
    ModuleEvent, ModuleOffer, ModuleSource, ONCE_BUDGET, PageDigests, PendingOrder, REF_GLOBAL,
    REF_KIND_SHIFT, REF_WAYPOINT, Ref, SEAT_BUDGET, SavedSlot, Stat, VarStore, VarValues, cell_ref,
    client_cell, client_cell_ref, client_object, control, decode_ref, ext_module_door,
    ext_module_image, ext_module_images, fnv1a, house_ref, ini_names, modifiers, module_claims,
    motion, page_digest, paths, seat_bot_houses, seat_mod_ai_houses, super_ref, type_ref, unit_ai,
    vars,
};

use crate::sim::ext_state::recorded::BotOperation;
use crate::skirmish_launch::BotSeatPolicy;
pub mod actions;
mod bots;
mod cells;
pub mod chains;
pub mod claims;
pub mod client_outbox;
pub mod client_reads;
mod standard_reads;
pub mod snapshot_view;
pub mod ingress;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
pub mod offline_async;
/// Trusted local player-proxy preview; not a Wasm import or room activation.
pub mod player_proxy;
pub mod bridge_policy;

/// Offline checkpoint envelope family, not a valid Wasm binary.
pub(super) const ASYNC_CHECKPOINT_PREFIX: &[u8] = b"VERA.ASYNC.CP";
/// Reserved inert slot identity. A missing worker fails closed (the export
/// traps); an active marker alone is not a valid checkpoint.
pub(super) const ASYNC_SLOT_MARKER: &[u8] = &[
    0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0, 5, 3, 1, 0, 1, 7, 21, 2, 6, 109, 101, 109, 111, 114, 121, 2, 0, 8, 111, 110, 95, 102, 114, 97, 109, 101, 0, 0, 10, 5, 1, 3, 0, 0, 11, 0, 15, 14, 118, 101, 114, 97, 46, 97, 115, 121, 110, 99, 46, 114, 49, 55,
];

pub mod decide;
mod events;
#[cfg(all(test, tests_sim_ext))]
mod find_tests;
pub mod held;
mod ini_start;
pub mod ini_triggers;
pub mod messages;
pub mod orders;
pub mod projectiles;
mod props;
mod random;
mod recorded;
mod rules;
mod supers;
mod triggers;
mod writes;

pub use actions::{ActionContext, run_action};
pub use bots::{BOT_NONE, BOT_PLAYING, BOT_STOPPED, BOT_WAITING};
pub use orders::{CheckedOrder, check_client_order};
pub use props::{View, type_property};
use rules::check_notify_collision;
pub use rules::{MapUi, PreparedExtModules, WasmPolicy, prepare_scenario_modules};

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::{CountryIdx, RuleSet};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::{TriggerRuntime, stock_definition, stock_team_type_name};
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::{DebugTools, FrameEffects, Simulation, TypeTechLevels, entity_object_type};

use chains::SimExtChains;
use decide::SimExtDecide;
use events::SimExtEvents;
use ini_start::SimExtIniStart;
use ini_triggers::SimExtIniTriggers;
use messages::SimExtMessages;
use orders::SimExtOrders;
use triggers::{SimExtTriggers, SimExtTriggersExtra};

/// Module log lines shown to the players per frame; the rest go only to the
/// log file.
const MAX_SHOWN_LOG_LINES: u32 = 8;
/// Characters of a shown log line.
const SHOWN_LOG_CHARS: usize = 160;
/// Variable IDs (RFC appendix "IDs"): Red Alert 2 locals 0..99, globals 100..149.
const LOCAL_VARS: std::ops::Range<i32> = 0..100;
const GLOBAL_VARS: std::ops::Range<i32> = 100..150;

/// Atomic action `AddMoney`: atomic actions are numbered from 1000 in
/// appendix 5.3 table order, where it is entry 15 (numbers are open question 5).
pub const ACTION_ADD_MONEY: i32 = actions::ADD_MONEY;

pub(crate) struct Slot {
    pub(crate) source: ModuleSource,
    /// A bot's file name, for what the players are told (RFC 0001 6j);
    /// `None` for the mod's and the map's. Shared, so a call lends it to
    /// [`bots::CallingBot`] without a copy.
    pub(crate) name: Option<std::sync::Arc<str>>,
    /// A bot's code, as the SHA-256 of its bytes: a cache of
    /// `module.bytes()` made when the slot is (not saved), which the state
    /// hash reads so games that run different bot code never start together
    /// (RFC 0001 6j). `None` for the mod's and the map's, whose bytes the
    /// rules digest and the map digest already compare.
    pub(crate) code_digest: Option<[u8; 32]>,
    pub(crate) module: SimModule,
    pub(crate) rng: SimRng,
    pub(crate) started: bool,
    /// Why the module stopped; it is never called again.
    pub(crate) disabled: Option<String>,
    /// Operations used by the latest `on_frame`.
    pub(crate) last_frame_ops: u64,
    /// Operations per frame this frame: `base_budget` plus `seat_budget`
    /// for each house this module claims (RFC 15.4, 6i), set at the start
    /// of each module phase.
    pub(crate) frame_budget: u64,
    /// [`FRAME_BUDGET`], or the `[VeraWasm]` budget for this source.
    pub(crate) base_budget: u64,
    /// `[VeraWasm] SeatBudget=`.
    pub(crate) seat_budget: u64,
    /// The "mod AI" seats its memory limit counts.
    pub(crate) memory_seats: usize,
    /// The frame the three counts below belong to. Saves resume at frame
    /// boundaries, so they carry only the configured budget.
    budget_frame: u32,
    /// `ProductionAllowed`, event delivery and `on_frame`. Decides whether
    /// another call starts and never shortens one.
    frame_ops_used: u64,
    /// The other decisions, apart from `Defeat`.
    decide_ops_used: u64,
    defeat_ops_used: u64,
    /// Orders waiting for the next command step ([`orders`]).
    pub(crate) orders: Vec<orders::PendingOrder>,
    /// The memory digests the state hash and the checksum read
    /// ([`PageDigests`]).
    pub(crate) digests: PageDigests,
}

impl Slot {
    fn roll_to(&mut self, frame: u32) {
        if self.budget_frame != frame {
            self.budget_frame = frame;
            self.frame_ops_used = 0;
            self.decide_ops_used = 0;
            self.defeat_ops_used = 0;
        }
    }

    /// Whether the module phase may start another call this frame. The call
    /// then has the whole frame budget (RFC section 5).
    pub(crate) fn may_start_call(&mut self, frame: u32) -> bool {
        self.roll_to(frame);
        self.frame_ops_used < self.frame_budget
    }

    pub(crate) fn charge_frame_ops(&mut self, frame: u32, used: u64) {
        self.roll_to(frame);
        self.frame_ops_used += used;
    }

    /// What decisions of `kind` count against, and its size (RFC section 5).
    fn decision_pool(&mut self, frame: u32, kind: i32) -> (&mut u64, u64) {
        self.roll_to(frame);
        let budget = self.frame_budget;
        match kind {
            EVENT_PRODUCTION_ALLOWED => (&mut self.frame_ops_used, budget),
            EVENT_DEFEAT => (&mut self.defeat_ops_used, (budget / 4).max(1)),
            _ => (&mut self.decide_ops_used, (budget / 2).max(1)),
        }
    }
}

/// The ids of four ascending lists, ascending, without allocating.
fn merge_ascending(mut lists: [&[u64]; 4]) -> impl Iterator<Item = u64> + '_ {
    std::iter::from_fn(move || {
        let list = lists
            .iter_mut()
            .filter(|list| !list.is_empty())
            .min_by_key(|list| list[0])?;
        let (&id, rest) = list.split_first()?;
        *list = rest;
        Some(id)
    })
}

/// How the players are told of a module: "the Mod module", or a bot's
/// file and seat ("the bot alpha.wasm on seat 3", the seat as `MultiN`
/// numbers it).
fn module_label(source: ModuleSource, name: Option<&str>) -> String {
    match source {
        ModuleSource::Bot(seat) => format!(
            "the bot {} on seat {}",
            name.unwrap_or("module"),
            u16::from(seat) + 1
        ),
        source => format!("the {source:?} module"),
    }
}

/// The live modules and this crate's bookkeeping for them, plugged into
/// `ExtModules::runtime_mut`. Only the slots reach the save and the state
/// hash ([`ExtRuntimeBackend`]); the rest is per-frame, so a save, which
/// resumes at a frame boundary, needs none of it.
#[derive(Default)]
pub(crate) struct ExtRuntime {
    pub(crate) slots: Vec<Slot>,
    /// Only trusted native observers can read this bounded runtime journal.
    /// It never feeds a deterministic guest or saved/hash state.
    pub(in crate::sim::ext_modules) receipt_journal: ingress::ReceiptJournal,
    /// What a StandardPlayer seat may read of the match's rules, built once.
    rules_gate: Option<client_reads::ClientRulesGate>,
    /// The observation each StandardPlayer seat took in the frame it names:
    /// a second call in that frame gets the same bytes, not another scan.
    seat_snapshots: std::collections::BTreeMap<u8, (u32, std::sync::Arc<[u8]>)>,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    async_workers: std::collections::BTreeMap<u8, offline_async::Controller>,
    /// (frame, lines shown) for [`MAX_SHOWN_LOG_LINES`]; it only limits
    /// what the players see.
    pub(crate) shown_log: (u32, u32),
    /// The last line a module logged since `init_ext_slot` cleared it, for
    /// the stop reason when that `vera_init` faults.
    pub(crate) last_log: Option<String>,
    /// How deep the module trigger chain on the stack is and how many
    /// chained firings this frame ran ([`chains`]).
    pub(crate) chain: chains::ChainState,
    /// Decision `random` substreams of the current frame ([`decide`]).
    pub(crate) decide: decide::DecideState,
    /// (frame, notifications sent) per source, for
    /// [`MAX_NOTIFIES_PER_FRAME`].
    pub(crate) notify_count: [(u32, u32); 2],
    /// What each bot did for its own house ([`BotHelp`]), in slot order.
    pub(crate) bot_help: Vec<(ModuleSource, BotHelp)>,
    /// The bots whose calls run, outermost first, each slot out of
    /// [`Self::slots`] meanwhile ([`SimExtRuntime::with_ext_module`]), for
    /// the `Bot*` house properties ([`bots`]).
    pub(crate) calling: Vec<bots::CallingBot>,
}

impl ExtRuntimeBackend for ExtRuntime {
    fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn status(&self) -> Vec<(ModuleSource, Option<String>)> {
        self.slots
            .iter()
            .map(|s| (s.source, s.disabled.clone()))
            .collect()
    }

    fn last_frame_ops(&self) -> Vec<u64> {
        self.slots.iter().map(|s| s.last_frame_ops).collect()
    }

    fn bot_help(&self) -> Vec<(ModuleSource, BotHelp)> {
        self.bot_help.clone()
    }

    fn record_order_receipt(&mut self, receipt: crate::sim::ext_state::OrderReceipt) {
        self.receipt_journal.push(receipt);
    }

    fn snapshot_slots(&self) -> Result<Vec<SavedSlot>, String> {
        self.slots
            .iter()
            .map(|slot| {
                let saved = SavedSlot {
                source: slot.source,
                name: slot.name.as_deref().map(str::to_owned),
                bytes: slot.module.bytes().to_vec(),
                state: slot.module.state(),
                rng: slot.rng.clone(),
                started: slot.started,
                disabled: slot.disabled.clone(),
                last_frame_ops: slot.last_frame_ops,
                frame_budget: slot.base_budget,
                seat_budget: slot.seat_budget,
                memory_seats: slot.memory_seats,
                orders: slot.orders.clone(),
                digests: slot.digests.clone(),
                };
                if slot.module.bytes() == ASYNC_SLOT_MARKER && slot.disabled.is_none() {
                    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
                    if let ModuleSource::Bot(seat) = slot.source {
                        if let Some(c) = self.async_workers.get(&seat) { return c.save_slot(saved); }
                    }
                    return Err("async slot has no settled worker checkpoint".into());
                }
                Ok(saved)
            })
            .collect()
    }

    fn slot_checksum_digests(&self) -> Vec<u32> {
        self.slots
            .iter()
            .map(|slot| {
                let globals = slot.module.globals().iter().flat_map(|g| g.to_le_bytes());
                fnv1a(globals.chain(slot.digests.bytes()))
            })
            .collect()
    }

    fn hash_bot_orders(&self, hasher: &mut dyn Hasher) {
        let mut h = DynHasher(hasher);
        let len: usize = self.slots.iter().map(|s| s.orders.len()).sum();
        len.hash(&mut h);
        for slot in &self.slots {
            for order in &slot.orders {
                order.hash(&mut h);
            }
        }
    }

    fn waiting_orders(&self) -> Vec<orders::PendingOrder> {
        self.slots
            .iter()
            .flat_map(|slot| slot.orders.iter().cloned())
            .collect()
    }

    fn hash_slots(&self, hasher: &mut dyn Hasher) {
        let mut h = DynHasher(hasher);
        for slot in &self.slots {
            slot.source.hash(&mut h);
            if let Some(digest) = slot.code_digest {
                digest.hash(&mut h);
                // Its file name too, which `BotFile` reads (RFC 0001 6j):
                // launches that name a seat's file differently differ at
                // the start check, as different code does.
                slot.name.hash(&mut h);
                // BotFrameOps is visible to other simulation modules and
                // survives a save, including after the bot has stopped.
                slot.last_frame_ops.hash(&mut h);
            }
            slot.started.hash(&mut h);
            slot.disabled.is_some().hash(&mut h);
            slot.rng.hash_state(&mut h);
            slot.module.globals().hash(&mut h);
            // Memory through its page digests, the digest the checksum
            // shares (RFC 15.1, item 7).
            slot.digests.hash(&mut h);
            slot.orders.hash(&mut h);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[inline]
pub(crate) fn ext_runtime(ext_modules: &ExtModules) -> Option<&ExtRuntime> {
    ext_modules.runtime().downcast_ref::<ExtRuntime>()
}

#[inline]
pub(crate) fn ext_slots(ext_modules: &ExtModules) -> &[Slot] {
    ext_runtime(ext_modules).map_or(&[], |rt| rt.slots.as_slice())
}

/// This crate's runtime, plugged in on first use. Private to the
/// `ext_modules` tree, like [`ext_slots_mut`].
#[inline]
fn ext_runtime_mut(ext_modules: &mut ExtModules) -> &mut ExtRuntime {
    ext_modules
        .runtime_mut()
        .get_or_insert_with(ExtRuntime::default)
}

#[inline]
fn ext_slots_mut(ext_modules: &mut ExtModules) -> &mut Vec<Slot> {
    &mut ext_runtime_mut(ext_modules).slots
}

/// Re-reads whether any module is loaded, after the slots changed.
#[inline]
fn sync_active(ext_modules: &mut ExtModules) {
    ext_modules.runtime_mut().refresh_active();
}

/// Takes the variable declarations from the loaded modules, in order.
pub(crate) fn declare_vars(ext_modules: &mut ExtModules) {
    let decls: Vec<(ModuleSource, Vec<vera20k_wasm_ext::VarDecl>)> = ext_slots(ext_modules)
        .iter()
        .map(|slot| (slot.source, slot.module.vars().to_vec()))
        .collect();
    ext_modules.declare_vars(
        decls
            .iter()
            .map(|(source, vars)| (*source, vars.as_slice())),
    );
}

/// Static hook table installed on `Simulation` by [`attach`].
pub static DRIVER: ExtDriverVTable = ExtDriverVTable {
    run_phase: |sim, rules, overlay_registry, effects| {
        sim.run_ext_module_phase_impl(rules, overlay_registry, effects);
    },
    decide: |sim, rules, ask| sim.decide_impl(rules, ask),
    raise_event: |sim, rules, effects, event| {
        sim.raise_module_event_impl(rules, effects, event);
    },
    apply_offer: |sim, rules, effects, handle, holder, offer| {
        sim.apply_module_offer_impl(rules, effects, handle, holder, offer);
    },
    take_due_orders: orders::take_due_orders,
    raise_command_outcome: |sim, rules, effects, sender, command, outcome| {
        sim.raise_module_command_outcome_impl(rules, effects, sender, command, outcome);
    },
    receive_message: messages::receive_module_message,
    restore: restore_ext_modules,
};

/// The module host's driver table, for
/// [`SimDrivers`](crate::sim::drivers::SimDrivers).
#[inline]
pub fn driver() -> &'static ExtDriverVTable {
    &DRIVER
}

/// Installing a module plugs the module host into its world.
fn attach_host(sim: &mut Simulation) {
    sim.attach_drivers(crate::sim::drivers::SimDrivers {
        commander: None,
        ext: Some(&DRIVER),
        teams: None,
    });
}

/// Extension methods on `Simulation` for installing and hosting Wasm extension modules.
pub trait SimExtModulesExt {
    fn install_ext_module(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        bytes: &[u8],
    ) -> Result<(), String>;

    fn install_scenario_ext_modules(
        &mut self,
        rules: &RuleSet,
        prepared: PreparedExtModules,
        rules_ini: IniFile,
    ) -> Result<(), String>;

    fn install_ini_triggers(
        &mut self,
        rules: &RuleSet,
        ini: &ini_triggers::IniTriggers,
    ) -> Result<(), String>;

    fn with_module_host<R>(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        f: impl FnOnce(&mut Host<'_, '_>) -> R,
    ) -> R;
}

impl SimExtModulesExt for Simulation {
    fn install_ext_module(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        bytes: &[u8],
    ) -> Result<(), String> {
        attach_host(self);
        self.install_ext_module_impl(rules, source, bytes)
    }

    fn install_scenario_ext_modules(
        &mut self,
        rules: &RuleSet,
        prepared: PreparedExtModules,
        rules_ini: IniFile,
    ) -> Result<(), String> {
        attach_host(self);
        self.install_scenario_ext_modules_impl(rules, prepared, rules_ini)
    }

    fn install_ini_triggers(
        &mut self,
        rules: &RuleSet,
        ini: &ini_triggers::IniTriggers,
    ) -> Result<(), String> {
        attach_host(self);
        self.install_ini_triggers_impl(rules, ini)
    }

    fn with_module_host<R>(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        f: impl FnOnce(&mut Host<'_, '_>) -> R,
    ) -> R {
        self.with_module_host_impl(rules, source, f)
    }
}

/// Test-only slot inspection helpers on `ExtModules` (requires `vera20k-sim-ext`).
#[cfg(any(test, feature = "test-support"))]
pub trait ExtModulesSlotExt {
    /// Each loaded module's memory size in bytes (`memory.size`).
    fn memory_bytes(&self) -> Vec<usize>;
    fn slot_memory_for_test(&self, slot: usize) -> Vec<u8>;
    fn slot_rng_state_for_test(&self, slot: usize) -> u64;
    fn slot_frame_budget_for_test(&self, slot: usize) -> u64;
    fn set_slot_frame_budget_for_test(&mut self, slot: usize, budget: u64);
    fn charge_slot_frame_ops_for_test(&mut self, slot: usize, frame: u32, used: u64);
}

#[cfg(any(test, feature = "test-support"))]
impl ExtModulesSlotExt for ExtModules {
    fn memory_bytes(&self) -> Vec<usize> {
        ext_slots(self)
            .iter()
            .map(|s| s.module.memory_len())
            .collect()
    }

    fn slot_memory_for_test(&self, slot: usize) -> Vec<u8> {
        ext_slots(self)[slot].module.memory()
    }

    fn slot_rng_state_for_test(&self, slot: usize) -> u64 {
        ext_slots(self)[slot].rng.state()
    }

    fn slot_frame_budget_for_test(&self, slot: usize) -> u64 {
        ext_slots(self)[slot].frame_budget
    }

    fn set_slot_frame_budget_for_test(&mut self, slot: usize, budget: u64) {
        ext_slots_mut(self)[slot].frame_budget = budget;
    }

    fn charge_slot_frame_ops_for_test(&mut self, slot: usize, frame: u32, used: u64) {
        ext_slots_mut(self)[slot].charge_frame_ops(frame, used);
    }
}

/// `lookup(Notify, name)` for the client (`client_lookup`, RFC 0001 section
/// 10): the ID of a notification name some simulation module of this match
/// declares in its `vera.notify` (ASCII case-insensitive), `None` for a name
/// none declares, so a client cannot match an undeclared name by its hash.
pub fn notify_id(sim: &Simulation, name: &str) -> Option<i32> {
    ext_slots(sim.ext_modules()).iter().find_map(|slot| {
        slot.module
            .notify_names()
            .iter()
            .find(|(declared, _)| declared.eq_ignore_ascii_case(name))
            .map(|(_, id)| *id)
    })
}

/// Object categories (appendix 8.3 `Category`).
const fn category_value(category: EntityCategory) -> i64 {
    match category {
        EntityCategory::Infantry => 0,
        EntityCategory::Unit => 1,
        EntityCategory::Aircraft => 2,
        EntityCategory::Structure => 3,
    }
}

/// The host a module sees during one call: the simulation, whose slot list
/// lacks the calling module's slot for the call, and that module's own state.
pub struct Host<'a, 'f> {
    pub sim: &'a mut Simulation,
    pub rules: &'a RuleSet,
    /// For the owners a write or action reaches (ChangeOwner, ...).
    pub overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub frame_effects: &'a mut FrameEffects<'f>,
    pub rng: &'a mut SimRng,
    pub source: ModuleSource,
    /// A bot's file name (`Slot::name`), which its log lines carry.
    pub name: Option<&'a str>,
    /// The calling module's queued orders.
    pub orders: &'a mut Vec<orders::PendingOrder>,
    /// The merged rules text (`rules_get`).
    pub rules_ini: Option<&'a IniFile>,
}

impl Host<'_, '_> {
    fn write_property_checked(
        &mut self,
        reference: i64,
        prop: i32,
        value: i64,
    ) -> Result<Status, Invalid> {
        let name = property_name(prop).unwrap_or_default();
        // A bot writes its own house's `ControlDomains`, `InstantProduction`
        // and `IgnorePrerequisites`, its objects' `Mission` and its triggers'
        // `Enabled` (RFC 0001 6j).
        if self.source.is_bot() {
            let own = match (decode_ref(reference)?, name) {
                (
                    Some(Ref::House(_)),
                    "ControlDomains" | "InstantProduction" | "IgnorePrerequisites",
                ) => self.is_seat_house(reference),
                (Some(Ref::Object(id)), "Mission") => self.owns_object(id),
                (Some(Ref::Object(_)), "Enabled") => !self.others_trigger(reference),
                _ => false,
            };
            if !own {
                return Ok(Status::Refused);
            }
        }
        if let Some((_, status)) = self.trigger_property(reference, prop, Some(value)) {
            return Ok(status);
        }
        if let Some(Ref::House(index)) = decode_ref(reference)? {
            match name {
                "ControlDomains" => return self.write_control_domains(index, value),
                "IgnorePrerequisites" | "InstantProduction" => {
                    let written = self.write_house_controls(index, name, value);
                    if value != 0 && matches!(written, Ok(Status::Ok)) {
                        self.count_bot_help(|help| match name {
                            "IgnorePrerequisites" => help.ignore_prerequisites += 1,
                            _ => help.instant_production += 1,
                        });
                    }
                    return written;
                }
                _ => {}
            }
        }
        if let Some(Ref::SuperWeapon { house, index }) = decode_ref(reference)? {
            return self.write_super_weapon(house, index, name, value);
        }
        if let Some(Ref::Object(id)) = decode_ref(reference)?
            && self.sim.entities().get(id).is_none()
            && self.sim.projectiles().get(id).is_some()
        {
            if name == "Target" {
                use crate::sim::combat::module_projectile::in_flight;
                decode_ref(value)?;
                return Ok(
                    if !in_flight(self.sim.projectiles(), self.sim.logic(), id) {
                        Status::Gone
                    } else if self.sim.retarget_module_projectile(id, value) {
                        Status::Ok
                    } else {
                        Status::Refused
                    },
                );
            }
            let now = self.sim.session().binary_frame();
            let modules = self.sim.ext_modules_mut();
            return Ok(projectiles::write_property(modules, id, now, name, value));
        }
        if let Some(Ref::Object(id)) = decode_ref(reference)?
            && self.sim.entities().get(id).is_some()
        {
            match name {
                "Health" => return Ok(self.write_health(id, value)),
                "Owner" => return self.write_owner(id, value),
                "Rank" => return self.write_rank(id, value),
                "Mission" => return self.order_mission(id, value, None),
                "Ammo" => return Ok(self.write_ammo(id, value)),
                "Online" => return Ok(self.write_online(id, value)),
                "DoorOpen" => return self.write_door(id, value),
                "ImageOverride" => return self.write_image_override(id, value),
                "TurretFacing" => return self.write_turret_facing(id, value),
                _ => {}
            }
        }
        let (_, status) = self.reader().read(reference, prop)?;
        Ok(match status {
            Status::Ok => Status::Refused,
            other => other,
        })
    }

    /// The house the calling bot plays, by array index (RFC 0001 6j);
    /// `None` for the mod's and the map's modules.
    fn seat_house(&self) -> Option<usize> {
        match self.source {
            ModuleSource::Bot(seat) => self.sim.ext_modules().claims().bot_house(seat),
            _ => None,
        }
    }

    /// Whether this call is a guest the host selected as a standard player.
    pub(super) fn is_standard_player(&self) -> bool {
        match self.source {
            ModuleSource::Bot(seat) => self
                .sim
                .ext_modules()
                .claims()
                .bot_policy_of_seat(seat)
                .is_some_and(crate::skirmish_launch::BotSeatPolicy::is_standard_player),
            _ => false,
        }
    }

    /// The seat's simulation-vision read gate; `None` for legacy bots, mods
    /// and map modules.
    fn standard_view(&self) -> Option<standard_reads::StandardSeatView<'_>> {
        if !self.is_standard_player() {
            return None;
        }
        let index = self.seat_house()?;
        standard_reads::StandardSeatView::new(self.sim, self.rules, index)
    }

    /// Counts a call with which the calling bot helped its own house
    /// ([`BotHelp`]); nothing for the mod's and the map's modules.
    fn count_bot_help(&mut self, count: impl FnOnce(&mut BotHelp)) {
        if !self.source.is_bot() {
            return;
        }
        let source = self.source;
        let helped = &mut ext_runtime_mut(self.sim.ext_modules_mut()).bot_help;
        let at = match helped.binary_search_by_key(&source, |(source, _)| *source) {
            Ok(at) => at,
            Err(at) => {
                helped.insert(at, (source, BotHelp::default()));
                at
            }
        };
        count(&mut helped[at].1);
    }

    /// Compare the full reference so a high house index cannot alias the
    /// bot's seat when a 32-bit host decodes it into a `usize`.
    fn is_seat_house(&self, reference: i64) -> bool {
        self.seat_house().map(house_ref) == Some(reference)
    }

    /// Whether object `id` belongs to the calling bot's house.
    fn owns_object(&self, id: u64) -> bool {
        let house = self
            .seat_house()
            .and_then(|index| self.sim.houses().order().get(index).copied());
        house.is_some_and(|house| {
            self.sim
                .entities()
                .get(id)
                .is_some_and(|entity| entity.owner() == house)
        })
    }

    /// Whether `reference` is a module trigger another module made; a bot
    /// changes only its own (RFC 0001 6j).
    fn others_trigger(&self, reference: i64) -> bool {
        matches!(decode_ref(reference), Ok(Some(Ref::Object(serial)))
            if self
                .sim
                .trigger_runtime()
                .module_triggers()
                .get(serial)
                .is_some_and(|trigger| trigger.source() != self.source))
    }

    /// Whether `reference` is a module trigger this call's bot made. A
    /// standard bot gets `Refused` for every other reference, so it cannot
    /// use trigger handles to probe object existence.
    fn standard_owns_trigger(&self, reference: i64) -> bool {
        matches!(decode_ref(reference), Ok(Some(Ref::Object(serial)))
            if self
                .sim
                .trigger_runtime()
                .module_triggers()
                .get(serial)
                .is_some_and(|trigger| trigger.source() == self.source))
    }

    /// A standard bot may bind an event subscription to a public TechnoType
    /// (delivery is filtered to its own actors) or to one of its own objects.
    fn standard_binding_allowed(&self, reference: i64) -> Result<bool, Invalid> {
        Ok(match decode_ref(reference)? {
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                ..
            }) => true,
            Some(Ref::Object(id)) => self.owns_object(id),
            _ => false,
        })
    }

    /// What this call's reads (`get`, `find`, `var_get`, filter clauses)
    /// go through: the simulation, read-only, with no client gate.
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            playfield_bounds: self.sim.playfield_bounds(),
            object_placement_scope_depth: self.sim.object_placement_scope_depth(),
            occupancy: self.sim.occupancy(),
            raw_occupation: self.sim.raw_cell_occupation(),
            entities: self.sim.entities(),
            spawn_managers: self.sim.spawn_managers(),
            miners: self.sim.miners(),
            bombs: self.sim.bombs(),
            voxel_anims: self.sim.voxel_anims(),
            interner: self.sim.interner(),
            type_tech_levels: self.sim.type_tech_levels(),
            production: self.sim.production(),
            terrain_objects: self.sim.terrain_objects(),
            session: self.sim.session(),
            debug_tools: self.sim.debug_tools(),
            fog: self.sim.fog(),
            alliances: self.sim.house_alliances(),
            projectiles: self.sim.projectiles(),
            logic: self.sim.logic(),
            active_wave_links: self.sim.active_wave_links(),
            teams: self.sim.team_script_vm(),
            houses: self.sim.houses(),
            resolved_terrain: self.sim.resolved_terrain(),
            overlay_grid: self.sim.overlay_grid(),
            zone_grid: self.sim.zone_grid(),
            power_states: self.sim.power_states(),
            super_weapons: self.sim.super_weapons(),
            lightning_storm: self.sim.lightning_storm(),
            triggers: self.sim.trigger_runtime(),
            ext_modules: self.sim.ext_modules(),
            rules: self.rules,
            overlay_registry: self.overlay_registry,
            gate: None,
        }
    }
}

/// The one reader of module-visible state (appendix 7, 8.2): property
/// reads, variable reads and `find`, over a simulation it never writes. The
/// module host reads through it ([`Host::reader`]); client modules read
/// through it too (`app::ui_modules::reads`), behind their visibility gate,
/// on whatever runtime the app reads (possibly the presentation copy).
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub(crate) playfield_bounds: Option<PlayfieldBounds>,
    pub(crate) object_placement_scope_depth: u32,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) raw_occupation: &'a RawCellOccupationGrid,
    pub(crate) entities: &'a EntityStore,
    pub(crate) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(crate) miners: &'a crate::sim::miner::MinerStore,
    pub(crate) bombs: &'a crate::sim::bomb::BombList,
    pub(crate) voxel_anims: &'a VoxelAnimStore,
    pub(crate) interner: &'a StringInterner,
    pub(crate) type_tech_levels: &'a TypeTechLevels,
    pub(crate) production: &'a ProductionState,
    pub(crate) terrain_objects: &'a TerrainObjectStore,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) debug_tools: &'a DebugTools,
    pub(crate) fog: &'a FogState,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) projectiles: &'a ProjectileStore,
    pub(crate) logic: &'a crate::sim::world::LogicVector,
    pub(crate) active_wave_links: &'a ActiveWaveLinks,
    pub(crate) teams: &'a dyn TeamRoster,
    pub(crate) houses: &'a Houses,
    pub(crate) resolved_terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    pub(crate) overlay_grid: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    pub(crate) zone_grid: Option<&'a crate::sim::pathfinding::zone_map::ZoneGrid>,
    pub(crate) power_states: &'a PowerStates,
    pub(crate) super_weapons: &'a std::collections::BTreeMap<
        crate::sim::intern::InternedId,
        std::collections::BTreeMap<
            crate::sim::intern::InternedId,
            crate::sim::superweapon::SuperWeaponInstance,
        >,
    >,
    pub(crate) lightning_storm: &'a LightningStorm,
    pub(crate) triggers: &'a TriggerRuntime,
    pub(crate) ext_modules: &'a crate::sim::ext_modules::ExtModules,
    pub(crate) rules: &'a RuleSet,
    /// For `Placeable` (the placement owner's overlay test).
    pub(crate) overlay_registry: Option<&'a OverlayTypeRegistry>,
    /// A client's view (RFC 10, "Client reads"); `None` in the simulation.
    /// With one, `find` lists only the candidates the gate admits and reads
    /// every clause through it.
    pub(crate) gate: Option<&'a dyn ReadGate>,
}

/// What a client may see of a `find` (RFC 10, "Client reads"; appendix 8.2
/// "client" column): which candidates exist for it, and how its clauses
/// read. Candidates it does not list are passed over like keys without a
/// candidate ([`FindPage::skip`]), so a page says nothing about them.
pub(crate) trait ReadGate {
    /// Whether `find` may list `reference`: an object, a cell or a
    /// superweapon reference.
    fn lists(&self, reference: i64) -> bool;
    /// A clause's reading of `prop` on `reference`, for the query's `view`.
    fn clause_read(&self, reference: i64, prop: i32, view: View) -> Result<(i64, Status), Invalid>;
    /// A clause's reading of variable `var` in `scope`.
    fn clause_var(&self, scope: i64, var: i32) -> Result<(i64, Status), Invalid>;
}

/// `has_kind`, the same in every call (the rules stage included); client
/// modules answer the simulation's tables with it too.
pub fn has_kind(rules: &RuleSet, table: i32, id: i32) -> bool {
    match table {
        vera20k_wasm_ext::triggers::TABLE_EVENT => {
            events::raises(rules, id)
                || vera20k_wasm_ext::decide::DECISION_ONLY_EVENTS.contains(&id)
                || matches!(
                    id,
                    vera20k_wasm_ext::triggers::EVENT_INI_ENTRY
                        | vera20k_wasm_ext::triggers::EVENT_INI_KEY
                )
        }
        TABLE_ACTION => actions::has_action(id, rules),
        TABLE_PROPERTY => property_name(id)
            .is_some_and(|name| READABLE.contains(&name) || Stat::wired_property(name).is_some()),
        TABLE_NAME_KIND => matches!(
            id,
            NAME_TECHNO_TYPE
                | NAME_WEAPON
                | NAME_WARHEAD
                | NAME_PROJECTILE
                | NAME_ANIM
                | NAME_VOXEL_ANIM
                | NAME_PARTICLE_SYSTEM
                | NAME_SUPER_WEAPON
                | NAME_COUNTRY
                | NAME_TEAM_TYPE
                | NAME_VARIABLE
                | NAME_PROPERTY
                | NAME_ACTION_KIND
                | NAME_STRING
                | NAME_MODULE_EVENT
                | NAME_NOTIFY
        ),
        TABLE_SCOPE => matches!(
            id,
            SCOPE_OBJECTS
                | SCOPE_HOUSES
                | SCOPE_CELLS
                | SCOPE_TYPES
                | SCOPE_MODIFIERS
                | SCOPE_SUPER_WEAPONS
                | SCOPE_PROJECTILES
        ),
        _ => false,
    }
}

/// `lookup` of the name kinds the rules answer; `None` for other kinds.
fn rules_name_id(rules: &RuleSet, kind: i32, name: &str) -> Option<Option<i32>> {
    Some(match kind {
        NAME_TECHNO_TYPE => rules.type_handle(name).map(|h| h.0 as i32),
        NAME_COUNTRY => rules.country_index(name).map(|c| i32::from(c.0)),
        NAME_WEAPON => rules.weapon_index(name).map(|i| i as i32),
        NAME_WARHEAD => rules.warhead_index(name).map(|i| i as i32),
        NAME_PROJECTILE => rules.projectile_index(name).map(|i| i as i32),
        NAME_SUPER_WEAPON => rules
            .super_weapon_index(name)
            .and_then(|i| i32::try_from(i).ok()),
        // The AnimType array position stock action 41 and `SpawnAnim` take;
        // the first of a repeated name, as the native name search finds it.
        NAME_ANIM => (0..)
            .map_while(|i| rules.anim_type_name_by_index(i).map(|anim| (i, anim)))
            .find(|(_, anim)| anim.eq_ignore_ascii_case(name))
            .map(|(i, _)| i),
        NAME_VOXEL_ANIM => rules
            .voxel_anim_type_id_by_name(name)
            .and_then(|id| i32::try_from(id.0).ok()),
        NAME_PARTICLE_SYSTEM => rules
            .ps_type_id_by_name(name)
            .and_then(|id| i32::try_from(id.0).ok()),
        _ => return None,
    })
}

/// `name_of` of the name kinds the rules answer; `None` for other kinds.
fn rules_id_name(rules: &RuleSet, kind: i32, id: i32) -> Option<Option<&str>> {
    Some(match kind {
        NAME_TECHNO_TYPE => techno_type(rules, id).map(|object| object.id.as_str()),
        NAME_COUNTRY => u16::try_from(id)
            .ok()
            .and_then(|id| rules.country_name(CountryIdx(id))),
        NAME_WEAPON => u32::try_from(id)
            .ok()
            .and_then(|id| rules.weapon_at(id))
            .map(|weapon| weapon.id.as_str()),
        NAME_WARHEAD => u32::try_from(id)
            .ok()
            .and_then(|id| rules.warhead_at(id))
            .map(|warhead| warhead.id.as_str()),
        NAME_PROJECTILE => u32::try_from(id)
            .ok()
            .and_then(|id| rules.projectile_at(id))
            .map(|projectile| projectile.id.as_str()),
        NAME_SUPER_WEAPON => usize::try_from(id)
            .ok()
            .and_then(|i| rules.super_weapon_order.get(i))
            .map(String::as_str),
        NAME_ANIM => rules.anim_type_name_by_index(id),
        NAME_VOXEL_ANIM => usize::try_from(id)
            .ok()
            .and_then(|i| rules.voxel_anim_types_iter().nth(i))
            .map(|anim| anim.name.as_str()),
        NAME_PARTICLE_SYSTEM => rules
            .particle_system_type_id_by_index(id)
            .map(|id| rules.particle_system_type(id).name.as_str()),
        _ => return None,
    })
}

/// The `name_of` answer for a name: an ID without one is invalid.
fn name_answer(name: Option<&str>, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
    name.map(|name| (name.to_owned(), Status::Ok))
        .ok_or_else(|| Invalid(format!("name kind {kind} has no ID {id}")))
}

/// `name_of(Variable, id)`. The Red Alert 2 variables have numbers, not
/// names.
/// `name_of` for name kinds `String` and `ModuleEvent` ([`ini_names`]).
fn ini_name_of(ini: &ini_names::IniNames, kind: i32, id: i32) -> (String, Status) {
    let name = match kind {
        NAME_STRING => ini.string(id),
        _ => ini.event(id).map(|r| r.name()),
    };
    name.map_or((String::new(), Status::NotFound), |name| {
        (name.to_owned(), Status::Ok)
    })
}

fn variable_name(vars: &VarStore, id: i32) -> Result<(String, Status), Invalid> {
    if id < FIRST_DECLARED_VAR {
        return Ok((String::new(), Status::NotFound));
    }
    name_answer(vars.name(id), NAME_VARIABLE, id)
}

/// TechnoType `id`: an index into the rules' type registry.
pub fn techno_type(rules: &RuleSet, id: i32) -> Option<&crate::rules::object_type::ObjectType> {
    let id = usize::try_from(id).ok()?;
    rules.all_objects().nth(id)
}

/// `lookup` of the name kinds the simulation answers, for a module of
/// `source` (whose variables a name without a `mod.`/`map.` prefix finds).
/// The module host and client modules (`client_lookup`) both answer with it;
/// `Property`, `ActionKind` and `ModuleAction` are the sandbox's.
pub(crate) fn lookup_name(
    triggers: &TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    source: ModuleSource,
    kind: i32,
    name: &str,
) -> (i32, Status) {
    let id = match kind {
        NAME_TEAM_TYPE => stock_definition(
            triggers,
            crate::sim::trigger_runtime::StockReferenceKind::Team,
            name,
        )
        .map(|index| index as i32),
        NAME_VARIABLE => ext_modules.vars().lookup(source, name),
        NAME_STRING => ext_modules.ini().string_id(name),
        NAME_MODULE_EVENT => ext_modules.ini().event_id(name),
        _ => match rules_name_id(rules, kind, name) {
            Some(id) => id,
            None => return (-1, Status::Unsupported),
        },
    };
    id.map_or((-1, Status::NotFound), |id| (id, Status::Ok))
}

/// `name_of` of the name kinds the simulation answers ([`lookup_name`]'s).
pub(crate) fn name_of_id(
    triggers: &TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    kind: i32,
    id: i32,
) -> Result<(String, Status), Invalid> {
    let name = match kind {
        NAME_VARIABLE => return variable_name(ext_modules.vars(), id),
        NAME_STRING | NAME_MODULE_EVENT => {
            return Ok(ini_name_of(ext_modules.ini(), kind, id));
        }
        NAME_TEAM_TYPE => usize::try_from(id)
            .ok()
            .and_then(|id| stock_team_type_name(triggers, id)),
        _ => match rules_id_name(rules, kind, id) {
            Some(name) => name,
            None => return Ok((String::new(), Status::Unsupported)),
        },
    };
    name_answer(name, kind, id)
}

impl SimHost for Host<'_, '_> {
    fn frame(&mut self) -> i32 {
        self.sim.session().binary_frame() as i32
    }

    fn random(&mut self, lo: i32, hi: i32) -> i32 {
        random::module_random(self.rng, lo, hi)
    }

    /// Appendix 1.1 `log`: a line in the in-game log. It goes to the game's
    /// log file and, [`MAX_SHOWN_LOG_LINES`] per frame and cut to
    /// [`SHOWN_LOG_CHARS`], to the players' message list.
    /// A bot's lines name its file and seat (RFC 0001 6j), so no bot passes
    /// its words off as the game's or another bot's.
    fn log(&mut self, line: &str) {
        log::info!(target: "ext_module", "{:?}: {line}", self.source);
        ext_runtime_mut(self.sim.ext_modules_mut()).last_log = Some(line.to_owned());
        let line = match self.source {
            ModuleSource::Bot(seat) => std::borrow::Cow::Owned(format!(
                "{} (seat {}): {line}",
                self.name.unwrap_or("bot"),
                u16::from(seat) + 1
            )),
            _ => std::borrow::Cow::Borrowed(line),
        };
        self.sim
            .ext_modules_mut()
            .keep_log(line.clone().into_owned());
        let frame = self.sim.session().binary_frame();
        let shown = &mut ext_runtime_mut(self.sim.ext_modules_mut()).shown_log;
        if shown.0 != frame {
            *shown = (frame, 0);
        }
        if shown.1 < MAX_SHOWN_LOG_LINES {
            shown.1 += 1;
            let text = line.chars().take(SHOWN_LOG_CHARS).collect();
            self.sim.post_module_notice(text);
        }
    }

    fn has_kind(&mut self, table: i32, id: i32) -> bool {
        if table == TABLE_PROPERTY
            && matches!(property_name(id), Some("BuildCost" | "VisibleBombAttachment"))
        {
            return self.is_standard_player();
        }
        if table == vera20k_wasm_ext::triggers::TABLE_EVENT
            && id == vera20k_wasm_ext::triggers::EVENT_ORDER_SUCCEEDED
        {
            return self.is_standard_player();
        }
        has_kind(self.rules, table, id)
    }

    fn lookup(&mut self, kind: i32, name: &str) -> Result<(i32, Status), Invalid> {
        // Map AI TeamTypes and the raw string table are simulation-only; their
        // names and ordinals are not standard-seat reader data.
        if self.is_standard_player() && (kind == NAME_STRING || kind == NAME_TEAM_TYPE) {
            return Ok((-1, Status::Refused));
        }
        Ok(lookup_name(
            self.sim.trigger_runtime(),
            self.sim.ext_modules(),
            self.rules,
            self.source,
            kind,
            name,
        ))
    }

    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
        // The string table also holds host bot metadata and other seat data.
        // Map AI TeamTypes are likewise simulation-only. A standard player
        // gets stable public name kinds, not raw strings or team definitions.
        if self.is_standard_player() && (kind == NAME_STRING || kind == NAME_TEAM_TYPE) {
            return Ok((String::new(), Status::Refused));
        }
        name_of_id(
            self.sim.trigger_runtime(),
            self.sim.ext_modules(),
            self.rules,
            kind,
            id,
        )
    }

    fn snapshot_capture(&mut self) -> Result<(std::sync::Arc<[u8]>, Status), Invalid> {
        let none = || std::sync::Arc::from([]);
        if !self.is_standard_player() {
            return Ok((none(), Status::Unsupported));
        }
        let ModuleSource::Bot(seat) = self.source else {
            return Ok((none(), Status::Unsupported));
        };
        let frame = self.sim.session().binary_frame();
        if let Some((taken, bytes)) = ext_runtime(self.sim.ext_modules())
            .and_then(|runtime| runtime.seat_snapshots.get(&seat))
            && *taken == frame
        {
            return Ok((bytes.clone(), Status::Ok));
        }
        match snapshot_view::capture_standard_snapshot(self.sim, self.rules, seat)? {
            Ok(snapshot) => {
                let bytes: std::sync::Arc<[u8]> = snapshot.encode().into();
                ext_runtime_mut(self.sim.ext_modules_mut())
                    .seat_snapshots
                    .insert(seat, (frame, bytes.clone()));
                Ok((bytes, Status::Ok))
            }
            Err(status) => Ok((none(), status)),
        }
    }

    fn query_entry(&mut self, actor: i64, target: i64) -> Result<(i64, Status), Invalid> {
        if !self.is_standard_player() {
            return Ok((0, Status::Unsupported));
        }
        let Some(owner) = self.seat_house().and_then(|index| self.sim.houses().order().get(index).copied()) else {
            return Ok((0, Status::Gone));
        };
        let (Some(Ref::Object(actor)), Some(Ref::Object(target))) = (decode_ref(actor)?, decode_ref(target)?) else {
            return Ok((0, Status::Gone));
        };
        Ok(match self.sim.module_entry_context(owner, actor, target, self.rules) {
            Some(available) => (i64::from(available), Status::Ok),
            None => (0, Status::Gone),
        })
    }

    fn submit_entry(&mut self, actor: i64, target: i64) -> Result<Status, Invalid> {
        let (available, status) = self.query_entry(actor, target)?;
        if status != Status::Ok {
            return Ok(status);
        }
        if available != 1 {
            return Ok(Status::Refused);
        }
        let Some(index) = self.seat_house() else {
            return Ok(Status::Gone);
        };
        // Through `order`, so that a recording captures it.
        self.order(house_ref(index), &Order {
            kind: 25, target, value: 0, units: vec![actor],
        })
    }

    fn query_factory(&mut self, holder: i64, scope: i32, category: i32, field: i32)
        -> Result<(i64, Status), Invalid> {
        use crate::sim::production::{FactoryHolder, PRODUCTION_STEPS, ProductionCategory};
        use vera20k_wasm_ext::factory_query as q;

        if !self.is_standard_player() {
            return Ok((0, Status::Unsupported));
        }
        if !(q::HOUSE..=q::PLAYER_BUILDING).contains(&scope)
            || !(q::EXISTS..=q::PRIMARY).contains(&field)
        {
            return Ok((0, Status::Unsupported));
        }
        let category = match category {
            0 => ProductionCategory::Building,
            1 => ProductionCategory::Defense,
            2 => ProductionCategory::Infantry,
            3 => ProductionCategory::Vehicle,
            4 => ProductionCategory::Ship,
            5 => ProductionCategory::Aircraft,
            _ => return Ok((0, Status::Unsupported)),
        };
        let Some(index) = self.seat_house() else { return Ok((0, Status::Gone)); };
        let Some(&owner) = self.sim.houses().order().get(index) else { return Ok((0, Status::Gone)); };
        let holder = match (scope, decode_ref(holder)?) {
            (q::HOUSE, Some(Ref::House(house))) if house == index => FactoryHolder::House(owner, category),
            (q::NATIVE_BUILDING | q::PLAYER_BUILDING, Some(Ref::Object(id))) => {
                if !self.sim.entities().get_with_status(id).is_some_and(|(entity, status)| {
                    entity.owner() == owner && status.is_active()
                        && entity.category() == crate::map::entities::EntityCategory::Structure
                }) {
                    return Ok((0, Status::Gone));
                }
                if scope == q::NATIVE_BUILDING {
                    FactoryHolder::Building(id)
                } else {
                    FactoryHolder::PlayerBuilding(id, category)
                }
            }
            _ => return Ok((0, Status::Gone)),
        };
        let production = self.sim.production();
        match field {
            q::EFFECTIVE_INDEPENDENT | q::RULE_INDEPENDENT => {
                if scope != q::HOUSE {
                    return Ok((0, Status::Unsupported));
                }
                let independent = if field == q::EFFECTIVE_INDEPENDENT {
                    self.sim.uses_per_factory_commands(self.rules, owner)
                } else {
                    self.rules.general.per_factory_queues
                };
                return Ok((i64::from(independent), Status::Ok));
            }
            q::EXACT_WAITING => {
                let FactoryHolder::PlayerBuilding(id, _) = holder else {
                    return Ok((0, Status::Unsupported));
                };
                // Count only demands scoped solely to this building. Shared
                // and multi-building demands must never be counted twice.
                let count = production.demands().iter().filter(|demand| {
                    demand.owner() == owner && demand.category() == category && demand.scope() == [id]
                }).count();
                return Ok((count as i64, Status::Ok));
            }
            q::PRIMARY => {
                let id = match holder {
                    FactoryHolder::Building(id) | FactoryHolder::PlayerBuilding(id, _) => id,
                    _ => return Ok((0, Status::Unsupported)),
                };
                return Ok((i64::from(production.is_primary_factory(id)), Status::Ok));
            }
            _ => {}
        }
        let factory = production.factories().factory(holder)
            .filter(|factory| factory.owner() == owner && factory.category() == category);
        if field == q::EXISTS {
            return Ok((i64::from(factory.is_some()), Status::Ok));
        }
        let Some(factory) = factory else { return Ok((0, Status::NotFound)); };
        let view = factory.view();
        let value = match field {
            q::GENERATION => match i64::try_from(view.construction_order()) {
                Ok(value) => value,
                Err(_) => return Ok((0, Status::Unsupported)),
            },
            q::PRODUCT_TYPE => match view.object {
                None => 0,
                Some(object) => match self.sim.interner().type_handle(object.type_id, self.rules) {
                    Some(handle) => type_ref(NAME_TECHNO_TYPE, handle.0),
                    None => return Ok((0, Status::NotFound)),
                },
            },
            q::PROGRESS => i64::from(view.progress.min(PRODUCTION_STEPS)) * 100 / i64::from(PRODUCTION_STEPS),
            q::READY => i64::from(view.complete_object().is_some()),
            q::QUEUED => i64::from(view.object.is_some()) + view.queue.len() as i64,
            q::BALANCE_OWED => i64::from(factory.balance()),
            q::SUSPENDED => i64::from(factory.suspended()),
            q::ON_HOLD => i64::from(factory.on_hold()),
            _ => return Ok((0, Status::Unsupported)),
        };
        Ok((value, Status::Ok))
    }

    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        if self.is_standard_player() {
            let name = property_name(prop).unwrap_or_default();
            let decoded = decode_ref(reference)?;
            // The host's seat identity is the seat's own public identity.
            if name == "SeatHouse" && matches!(decoded, Some(Ref::Global)) {
                return Ok((self.seat_house().map_or(0, house_ref), Status::Ok));
            }
            // String properties of public types and globals get their ID the
            // same way as for any module, but only after this reference is
            // known to be public (never a house's bot metadata).
            let public_text = if matches!(
                decoded,
                Some(Ref::Type { .. }) | Some(Ref::Global)
            ) {
                self.reader().property_text(decoded.expect("matched Some above"), name)?
            } else {
                None
            };
            if let Some(text) = public_text {
                return Ok(match text {
                    Ok(text) => (
                        i64::from(self.sim.ext_modules_mut().ini_mut().intern(&text)),
                        Status::Ok,
                    ),
                    Err(status) => (0, status),
                });
            }
            let Some(index) = self.seat_house() else {
                return Ok((0, Status::Gone));
            };
            let Some(view) = standard_reads::StandardSeatView::new(self.sim, self.rules, index)
            else {
                return Ok((0, Status::Gone));
            };
            return view.get(reference, prop);
        }
        if let Some(answer) = self.trigger_property(reference, prop, None) {
            return Ok(answer);
        }
        // A string property's text gets its string ID here, added when new.
        let name = property_name(prop).unwrap_or_default();
        if name == "SeatHouse" && matches!(decode_ref(reference)?, Some(Ref::Global)) {
            return Ok((self.seat_house().map_or(0, house_ref), Status::Ok));
        }
        if let Some(decoded) = decode_ref(reference)?
            && let Some(text) = self.reader().property_text(decoded, name)?
        {
            return Ok(match text {
                Ok(text) => (
                    i64::from(self.sim.ext_modules_mut().ini_mut().intern(&text)),
                    Status::Ok,
                ),
                Err(status) => (0, status),
            });
        }
        self.reader().read(reference, prop)
    }

    fn set(&mut self, reference: i64, prop: i32, value: i64) -> Result<Status, Invalid> {
        if self.is_standard_player() {
            return Ok(Status::Refused);
        }
        let result = self.write_property_checked(reference, prop, value)?;
        if result == Status::Ok && property_name(prop) != Some("Enabled") {
            self.sim
                .ext_modules_mut()
                .recorded_bots_mut()
                .capture(self.source, || BotOperation::Set {
                    reference,
                    prop,
                    value,
                });
        }
        Ok(result)
    }

    fn modify(
        &mut self,
        reference: i64,
        prop: i32,
        op: i32,
        value: i64,
        frames: i32,
        source: i64,
        group: i32,
    ) -> Result<(i64, Status), Invalid> {
        // A bot changes nothing but its own house's play (RFC 0001 6j).
        if self.source.is_bot() {
            return Ok((0, Status::Refused));
        }
        let name = property_name(prop).unwrap_or_default();
        if !matches!(decode_ref(source)?, None | Some(Ref::Object(_))) {
            return Err(Invalid(format!(
                "modifier source {source:#x} is not an object"
            )));
        }
        let house = match decode_ref(reference)? {
            None => return Ok((0, Status::Gone)),
            Some(Ref::Object(id)) => {
                if self.sim.entities().get(id).is_none() {
                    return Ok((0, Status::Gone));
                }
                None
            }
            Some(Ref::House(index)) => {
                if self.sim.houses().order().get(index).is_none() {
                    return Ok((0, Status::Gone));
                }
                Some(index)
            }
            Some(_) => {
                return Err(Invalid(format!("{reference:#x} is not an object or house")));
            }
        };
        let Some(stat) = Stat::wired_property(name) else {
            // Appendix 7.2's other properties are not wired (in this
            // build); the rest are not modifiable.
            let modifiable = property_id_range(MODIFIABLE).contains(&prop);
            return Ok((
                0,
                if modifiable {
                    Status::Unsupported
                } else {
                    Status::Refused
                },
            ));
        };
        // A house takes its own properties (`BuildTimeMultiplier`), an
        // object the rest (RFC 0001 0.3.0, module docs of `modifiers`); a
        // house modifier's target is the house's reference.
        if stat.on_house() != house.is_some() {
            return Ok((0, Status::Refused));
        }
        let target = reference as u64;
        let op = ModifierOp::from_abi(op);
        // A mask (`ImmunityFlags`) takes only an override of its bits.
        if !stat.admits(op, value) {
            return Ok((0, Status::Refused));
        }
        if matches!(stat, Stat::PrimaryWeapon | Stat::SecondaryWeapon)
            && self.rules.weapon_at(value as u32).is_none()
        {
            return Ok((0, Status::NotFound));
        }
        let frame = self.sim.session().binary_frame();
        let modifier = Modifier {
            target,
            stat,
            op,
            value,
            expires: u32::try_from(frames)
                .ok()
                .map(|frames| frame.saturating_add(frames)),
            source,
            group,
            origin: self.source,
        };
        match self
            .sim
            .add_module_modifier(self.rules, self.frame_effects, modifier)
        {
            Some(handle) => Ok((handle as i64, Status::Ok)),
            None => Ok((0, Status::Refused)),
        }
    }

    fn unmodify(&mut self, modifier: i64) -> Result<Status, Invalid> {
        if self.source.is_bot() {
            return Ok(Status::Refused);
        }
        let handle = match decode_ref(modifier)? {
            None => return Ok(Status::Gone),
            Some(Ref::Object(handle)) => handle,
            Some(_) => return Err(Invalid(format!("{modifier:#x} is not a modifier"))),
        };
        Ok(
            match self
                .sim
                .remove_module_modifier(self.rules, self.frame_effects, handle)
            {
                true => Status::Ok,
                false => Status::Gone,
            },
        )
    }

    fn find(&mut self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        if let Some(view) = self.standard_view() {
            return view.find(query, cap);
        }
        self.reader().find(query, cap)
    }

    fn var_get(&mut self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        if let Some(view) = self.standard_view() {
            return view.var_get(scope, var);
        }
        self.reader().read_var(scope, var)
    }

    fn var_set(&mut self, scope: i64, var: i32, value: i64) -> Result<Status, Invalid> {
        if self.source.is_bot() {
            return Ok(Status::Refused);
        }
        write_module_var(self.sim, scope, var, value)
    }

    fn action(
        &mut self,
        kind: i32,
        target: i64,
        params: &ActionParams,
        text: &str,
    ) -> Result<(i64, Status), Invalid> {
        if self.is_standard_player() {
            return Ok((0, Status::Refused));
        }
        // A bot runs `AddMoney` on its own house and `AttachRoutine` /
        // `DetachRoutine` on its own units (RFC 0001 6j; seat ownership is
        // checked inside `attach_routine` / `detach_routine` after parameter
        // validation so bots and non-bots share identical error semantics).
        if self.source.is_bot() {
            let allowed = match kind {
                ACTION_ADD_MONEY => self.is_seat_house(target),
                actions::ATTACH_ROUTINE | actions::DETACH_ROUTINE => true,
                _ => false,
            };
            if !allowed {
                return Ok((0, Status::Refused));
            }
        }
        let context = ActionContext {
            rules: self.rules,
            overlay_registry: self.overlay_registry,
            frame_effects: &mut *self.frame_effects,
            text,
            trigger_house: None,
            source: self.source,
        };
        let done = run_action(self.sim, kind, target, params, context);
        if matches!(done, Ok((_, Status::Ok))) {
            self.sim
                .ext_modules_mut()
                .recorded_bots_mut()
                .capture(self.source, || BotOperation::Action {
                    kind,
                    target,
                    params: *params,
                    text: text.to_owned(),
                });
        }
        if kind == ACTION_ADD_MONEY && matches!(done, Ok((_, Status::Ok))) {
            self.count_bot_help(|help| {
                help.add_money += 1;
                help.add_money_credits = help.add_money_credits.saturating_add(params.value);
            });
        }
        done
    }

    fn create_projectile(
        &mut self,
        origin: i64,
        params: &ActionParams,
        spec: &vera20k_wasm_ext::decide::ProjectileSpec,
    ) -> Result<(i64, Status), Invalid> {
        if self.source.is_bot() {
            return Ok((0, Status::Refused));
        }
        let context = ActionContext {
            rules: self.rules,
            overlay_registry: self.overlay_registry,
            frame_effects: &mut *self.frame_effects,
            text: "",
            trigger_house: None,
            source: self.source,
        };
        actions::create_projectile(self.sim, origin, params, spec, context)
    }

    fn trigger_create(
        &mut self,
        def: &vera20k_wasm_ext::TriggerDef,
    ) -> Result<(i64, Status), Invalid> {
        self.create_trigger(def)
    }

    fn trigger_remove(&mut self, trigger: i64) -> Result<Status, Invalid> {
        if self.is_standard_player() && !self.standard_owns_trigger(trigger) {
            return Ok(Status::Refused);
        }
        if self.source.is_bot() && self.others_trigger(trigger) {
            return Ok(Status::Refused);
        }
        self.remove_trigger(trigger)
    }

    fn trigger_bind(&mut self, trigger: i64, reference: i64) -> Result<Status, Invalid> {
        if self.is_standard_player()
            && (!self.standard_owns_trigger(trigger)
                || !self.standard_binding_allowed(reference)?)
        {
            return Ok(Status::Refused);
        }
        if self.source.is_bot() && self.others_trigger(trigger) {
            return Ok(Status::Refused);
        }
        self.bind_trigger(trigger, reference, true)
    }

    fn trigger_unbind(&mut self, trigger: i64, reference: i64) -> Result<Status, Invalid> {
        if self.is_standard_player()
            && (!self.standard_owns_trigger(trigger)
                || !self.standard_binding_allowed(reference)?)
        {
            return Ok(Status::Refused);
        }
        if self.source.is_bot() && self.others_trigger(trigger) {
            return Ok(Status::Refused);
        }
        self.bind_trigger(trigger, reference, false)
    }

    fn rules_get(&mut self, section: &str, key: &str) -> Result<(Option<String>, Status), Invalid> {
        if self.is_standard_player() {
            return Ok(match self.rules_ini {
                Some(ini) => {
                    let runtime = ext_runtime_mut(self.sim.ext_modules_mut());
                    let gate = runtime
                        .rules_gate
                        .get_or_insert_with(|| client_reads::ClientRulesGate::from_ini(ini));
                    client_reads::rules_get_from_ini(ini, Some(gate), section, key)?
                }
                None => (None, Status::Unsupported),
            });
        }
        Ok(match self.rules_ini {
            Some(ini) => (rules::raw_rules_value(ini, section, key), Status::Ok),
            None => (None, Status::Unsupported),
        })
    }

    /// During a match only allowlisted keys are writable (RFC 8, 0.3.0):
    /// the production keys of `production::LiveProductionRules`, which
    /// take effect at once; every house's builds take the new rate at the
    /// end of the module phase, as a power change gives it. Another key is `Refused`, a TechnoType
    /// section naming no type `NotFound`.
    fn rules_set(&mut self, section: &str, key: &str, value: &str) -> Result<Status, Invalid> {
        use crate::sim::production::LiveWrite;
        if self.source.is_bot() {
            return Ok(Status::Refused);
        }
        Ok(
            match self.sim.write_live_rule(self.rules, section, key, value) {
                LiveWrite::Written => Status::Ok,
                LiveWrite::NotAllowed => Status::Refused,
                LiveWrite::NoSuchType => Status::NotFound,
            },
        )
    }

    fn ini_register(
        &mut self,
        kind: i32,
        section: i32,
        name: &str,
        key: i32,
    ) -> Result<(i32, Status), Invalid> {
        if self.source.is_bot() {
            return Ok((0, Status::Refused));
        }
        self.sim
            .ext_modules_mut()
            .ini_mut()
            .register(self.source, kind, section, name, key)
    }

    fn order(&mut self, house: i64, order: &Order) -> Result<Status, Invalid> {
        let status = self.queue_order(house, order)?;
        if status == Status::Ok {
            self.sim
                .ext_modules_mut()
                .recorded_bots_mut()
                .capture(self.source, || BotOperation::Order {
                    house,
                    kind: order.kind,
                    target: order.target,
                    value: order.value,
                    units: order.units.clone(),
                });
        }
        Ok(status)
    }

    fn order_at(&mut self, frame: u32, ordinal: u32, order: &Order) -> Result<(i64, Status), Invalid> {
        self.queue_order_at(frame, ordinal, order)
    }

    /// `send_notify` (RFC 0001 section 10): `to` is a house reference or 0
    /// for the observers; a house that does not exist is `Gone`. Past
    /// [`MAX_NOTIFIES_PER_FRAME`] this frame `Refused`. The notification
    /// goes to the client outbox, never into simulation state.
    fn send_notify(&mut self, to: i64, id: i32, data: &[u8]) -> Result<Status, Invalid> {
        // A bot shows nothing to players (RFC 0001 6j).
        let Some(source) = self.source.client_source() else {
            return Ok(Status::Refused);
        };
        if to != 0 && self.reader().house(to)?.is_none() {
            return Ok(Status::Gone);
        }
        let frame = self.sim.session().binary_frame();
        let count = &mut ext_runtime_mut(self.sim.ext_modules_mut()).notify_count[source as usize];
        if count.0 != frame {
            *count = (frame, 0);
        }
        if count.1 >= MAX_NOTIFIES_PER_FRAME {
            return Ok(Status::Refused);
        }
        count.1 += 1;
        self.sim.ext_modules_mut().push_client_notify(ClientNotify {
            to,
            source,
            id,
            data: data.to_vec(),
        });
        Ok(Status::Ok)
    }
}

/// The properties [`Host::get`] reads (others answer `Unsupported`).
const READABLE: &[&str] = &[
    "Type",
    "Owner",
    "Category",
    "Health",
    "Strength",
    "HealthPercent",
    "X",
    "Y",
    "Z",
    "Cell",
    "Index",
    "Money",
    "PowerOutput",
    "PowerDrain",
    "LowPower",
    "IsDefeated",
    "IsHuman",
    "Rank",
    "Mission",
    "Ammo",
    "Online",
    "Cost",
    "LandType",
    "Height",
    "Overlay",
    "Ore",
    "Waypoint",
    "CellTag",
    "Frame",
    "PlayerCount",
    "GameSpeed",
    // Objects (props.rs).
    "Layer",
    "Target",
    "Experience",
    "Storage",
    "Transport",
    "PassengerCount",
    "TransportSpaceLeft",
    "Team",
    "Tag",
    "DisguiseType",
    "DisguiseOwner",
    "Moving",
    "Facing",
    "TurretFacing",
    "Armor",
    // Objects for driving a house (props.rs, RFC 0001 6i).
    "Destination",
    "WeaponReady",
    "Deployed",
    "OnMap",
    "UnderConstruction",
    "Parasite",
    // Bridges (props.rs, cells.rs; RFC 0001 0.6.0).
    "OnBridge",
    "BridgeDeck",
    // Objects past the first set (props.rs).
    "Cloaked",
    "NearbyEnemyCount",
    "TargetInRange",
    "CanFireAtTarget",
    "DoorOpen",
    "Animating",
    "ImageOverride",
    // Projectiles (projectiles.rs, appendix 7.4).
    "VX",
    "VY",
    "VZ",
    "Source",
    "Data0",
    "Data1",
    // Viewpoint properties: in filter clauses and queries only.
    "Relation",
    "Revealed",
    "Placeable",
    "Visible",
    "Engage",
    "Buildable",
    "ProductionQueued",
    // Strings (props.rs): a type's name, the multiplayer mode.
    "Name",
    "GameMode",
    // Houses.
    "TechLevel",
    "Country",
    "ControlDomains",
    "IgnorePrerequisites",
    "InstantProduction",
    "Factory.Building.Type",
    "Factory.Building.Progress",
    "Factory.Building.Ready",
    "Factory.Building.Queued",
    "Factory.Defense.Type",
    "Factory.Defense.Progress",
    "Factory.Defense.Ready",
    "Factory.Defense.Queued",
    "Factory.Infantry.Type",
    "Factory.Infantry.Progress",
    "Factory.Infantry.Ready",
    "Factory.Infantry.Queued",
    "Factory.Vehicle.Type",
    "Factory.Vehicle.Progress",
    "Factory.Vehicle.Ready",
    "Factory.Vehicle.Queued",
    "Factory.Naval.Type",
    "Factory.Naval.Progress",
    "Factory.Naval.Ready",
    "Factory.Naval.Queued",
    "Factory.Aircraft.Type",
    "Factory.Aircraft.Progress",
    "Factory.Aircraft.Ready",
    "Factory.Aircraft.Queued",
    // Superweapons (supers.rs).
    "Ready",
    "ChargePercent",
    // Types and rules (props.rs).
    "Soylent",
    "Speed",
    "ROT",
    "Crushable",
    "Selfhealing",
    "Explodes",
    "Power",
    "Sight",
    "InitialAmmo",
    "Passengers",
    "SizeLimit",
    "Points",
    "Damage",
    "ROF",
    "Burst",
    "MinimumRange",
    "Range",
    "CellSpread",
    "PercentAtMax",
    "Wall",
    "Wood",
    "Sparky",
    "Fire",
    "Conventional",
    "Rocker",
    "InfDeath",
    // Globals (cells.rs).
    "Difficulty",
    "MissionTimer",
    "MissionTimerRunning",
    "AmbientLight",
    "IonStormActive",
    "AutomationAllowed",
    // The house a bot plays (RFC 0001 6j, `Host::get`).
    "SeatHouse",
    // The bot playing a house (RFC 0001 6j, 0.6.10; bots.rs). A house's
    // `Difficulty` shares the global entry above.
    "BotStatus",
    "BotSeat",
    "BotFile",
    "BotDigest",
    "BotFrameOps",
    // Cells (cells.rs): Zone.<MovementZone>, Obstructed, Passable.<SpeedType>.
    "Zone.Normal",
    "Zone.Crusher",
    "Zone.Destroyer",
    "Zone.AmphibiousDestroyer",
    "Zone.AmphibiousCrusher",
    "Zone.Amphibious",
    "Zone.Subterrannean",
    "Zone.Infantry",
    "Zone.InfantryDestroyer",
    "Zone.Fly",
    "Zone.Water",
    "Zone.WaterBeach",
    "Zone.CrusherAll",
    "Obstructed",
    "Passable.Foot",
    "Passable.Track",
    "Passable.Wheel",
    "Passable.Hover",
    "Passable.Winged",
    "Passable.Float",
    "Passable.Amphibious",
    "Passable.FloatBeach",
];

/// Appendix 7.2's modifiable properties: `PROPERTIES` from the first to the
/// last name.
const MODIFIABLE: (&str, &str) = ("ArmorMultiplier", "PowerOutage");

fn property_id_range((first, last): (&str, &str)) -> std::ops::RangeInclusive<i32> {
    let id = |name| vera20k_wasm_ext::property_id(name).unwrap_or(-1);
    id(first)..=id(last)
}

impl Reader<'_> {
    /// `find`, by scope (appendix 8.2).
    pub(crate) fn find(&self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        match query.scope {
            SCOPE_OBJECTS => self.find_objects(query, cap),
            SCOPE_HOUSES => self.find_houses(query, cap),
            SCOPE_CELLS => self.find_cells(query, cap),
            SCOPE_TYPES => self.find_types(query, cap),
            SCOPE_MODIFIERS => self.find_modifiers(query, cap),
            SCOPE_SUPER_WEAPONS => self.find_super_weapons(query, cap),
            SCOPE_PROJECTILES => self.find_projectiles(query, cap),
            _ => Ok((FindPage::default(), Status::Unsupported)),
        }
    }

    /// A house reference's house; `None` for a house that does not exist.
    fn house(&self, reference: i64) -> Result<Option<crate::sim::intern::InternedId>, Invalid> {
        if reference & HOUSE_REF_BIT == 0 || reference >> 48 != 0 {
            return Err(Invalid(format!("{reference:#x} is not a house reference")));
        }
        let index = (reference & !HOUSE_REF_BIT) as usize;
        Ok(self.houses.order().get(index).copied())
    }

    /// A property, as `get` reads it: without a viewpoint.
    pub fn read(&self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        self.read_in(reference, prop, View::default())
    }

    /// A property read for `view` (appendix 7, "Viewpoint"): a filter
    /// clause reads for the trigger house, a query for its `viewpoint` (a
    /// house, or an object: `Engage` reads for it, the house properties for
    /// its owner). A direct `get` has none, and the viewpoint properties
    /// answer `Unsupported` there.
    pub fn read_in(&self, reference: i64, prop: i32, view: View) -> Result<(i64, Status), Invalid> {
        let name = property_name(prop).unwrap_or_default();
        let Some(reference) = decode_ref(reference)? else {
            return Ok((0, Status::Gone));
        };
        // A string property outside `get` adds no string: a text not yet
        // held has no ID to match.
        if let Some(text) = self.property_text(reference, name)? {
            return Ok(match text {
                Ok(text) if text.is_empty() => (0, Status::Ok),
                Ok(text) => self
                    .ext_modules
                    .ini()
                    .string_id(&text)
                    .map_or((0, Status::NotFound), |id| (i64::from(id), Status::Ok)),
                Err(status) => (0, status),
            });
        }
        Ok(match reference {
            Ref::Object(id) => match self.entities.get_with_hot(id) {
                Some((entity, hot)) => match name {
                    "Relation" => self.relation(entity.owner(), view),
                    "Visible" => self.visible(entity, hot.status(), view),
                    "Engage" => self.engage(id, view),
                    _ => self.object_property(entity, hot, name),
                },
                None if self.projectiles.get(id).is_some() => self.projectile_property(id, name),
                None => match self.ext_modules.modifiers().get(id) {
                    Some(modifier) => modifier
                        .property(name, self.session.binary_frame())
                        .map_or((0, Status::Unsupported), |value| (value, Status::Ok)),
                    None => (0, Status::Gone),
                },
            },
            Ref::House(index) if name == "Relation" => {
                match self.houses.order().get(index).copied() {
                    Some(house) => self.relation(house, view),
                    None => (0, Status::Gone),
                }
            }
            Ref::House(index) => self.house_property(index, name),
            Ref::SuperWeapon { house, index } => self.super_weapon_property(house, index, name),
            Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            } if name == "Buildable" => self.buildable(id, view)?,
            Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            } if name == "ProductionQueued" => self.production_queued(id, view)?,
            Ref::Type { kind, id } => type_property(self.rules, kind, id, name)?,
            Ref::Cell { x, y } => self.cell_property(x, y, name, view),
            Ref::Waypoint(number) => match self.waypoint_cell(number) {
                Some((x, y)) => self.cell_property(x, y, name, view),
                None => (0, Status::NotFound),
            },
            Ref::Global => self.global_property(name),
        })
    }

    /// A variable, as `var_get` reads it.
    pub(crate) fn read_var(&self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        if var >= FIRST_DECLARED_VAR {
            let holder =
                module_var_holder(self.entities, self.houses, self.ext_modules, scope, var)?;
            return Ok(self.ext_modules.vars().read(var, holder));
        }
        let (global, index) = stock_variable(scope, var)?;
        let runtime = self.triggers;
        let set = if global {
            runtime.global_variable_is_set(index)
        } else {
            runtime.local_variable_is_set(index)
        };
        Ok((i64::from(set), Status::Ok))
    }

    /// TechnoType `id`: an index into the rules' type registry.
    fn techno_type(&self, id: i32) -> Option<&crate::rules::object_type::ObjectType> {
        techno_type(self.rules, id)
    }

    /// An object's property (appendix 7.1).
    fn object_property(
        &self,
        entity: &GameEntity,
        hot: crate::sim::entity_store::HotRow,
        name: &str,
    ) -> (i64, Status) {
        let status = hot.status();
        let object = || entity_object_type(self.interner, entity, self.rules);
        let value = match name {
            "Type" => match object().and_then(|o| self.rules.type_handle(&o.id)) {
                Some(handle) => type_ref(NAME_TECHNO_TYPE, handle.0),
                None => return (0, Status::NotFound),
            },
            "Owner" => match self.houses.index_of(entity.owner()) {
                Some(index) => house_ref(index),
                None => return (0, Status::Gone),
            },
            "Category" => category_value(entity.category()),
            "Health" => i64::from(hot.health().current()),
            "Strength" | "HealthPercent" => {
                let Some(strength) = object().map(|o| o.strength) else {
                    return (0, Status::NotFound);
                };
                if name == "Strength" {
                    i64::from(strength)
                } else if strength > 0 {
                    i64::from(hot.health().current()) * 100 / i64::from(strength)
                } else {
                    0
                }
            }
            "X" | "Y" => {
                let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                i64::from(if name == "X" { x } else { y })
            }
            "Z" => i64::from(crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                status.on_bridge(),
                self.resolved_terrain,
            )),
            "Cell" => cell_ref(entity.position.rx(), entity.position.ry()),
            "Rank" => match entity.veterancy.rank_kind() {
                crate::sim::combat::veterancy::VeterancyRank::Rookie => 0,
                crate::sim::combat::veterancy::VeterancyRank::Veteran => 1,
                crate::sim::combat::veterancy::VeterancyRank::Elite => 2,
            },
            // `None` (255) for no mission (appendix 8.3).
            "Mission" => match hot.mission().current().raw() {
                -1 => 255,
                raw => i64::from(raw),
            },
            "Ammo" => match entity.ammo() {
                Some(ammo) => i64::from(ammo.current()),
                None => return (0, Status::Unsupported),
            },
            "Online" if entity.category() == EntityCategory::Structure => {
                i64::from(entity.building_online())
            }
            "Online" => return (0, Status::Unsupported),
            "ImmunityFlags" => match object() {
                Some(object) => entity.immunity_flags(object, self.rules),
                None => return (0, Status::Unsupported),
            },
            // The weapon the object's own slot holds now, -1 for none.
            "PrimaryWeapon" | "SecondaryWeapon" => match object() {
                Some(object) => {
                    let slot = i32::from(name == "SecondaryWeapon");
                    crate::sim::combat::combat_weapon::own_weapon(entity, object, slot, self.rules)
                        .and_then(|record| self.rules.weapon_index(record.weapon_id?))
                        .map_or(-1, i64::from)
                }
                None => return (0, Status::NotFound),
            },
            _ => match Stat::wired_property(name) {
                Some(stat) => entity.effective_stat(stat),
                None => return self.more_object_property(entity, status, name),
            },
        };
        (value, Status::Ok)
    }

    /// A house's property (appendix 7.5).
    fn house_property(&self, index: usize, name: &str) -> (i64, Status) {
        let Some(id) = self.houses.order().get(index).copied() else {
            return (0, Status::Gone);
        };
        let Some(house) = self.houses.get(&id) else {
            return (0, Status::Gone);
        };
        if let Some(answer) = self.bot_property(index, name) {
            return answer;
        }
        let power = self.power_states.get(&id);
        let (output, drain) = power.map_or((0, 0), |p| p.effective_totals());
        let value = match name {
            "Index" => index as i64,
            "Money" => i64::from(house.economy().available_money()),
            "PowerOutput" => i64::from(output),
            "PowerDrain" => i64::from(drain),
            "LowPower" => i64::from(power.is_some_and(|p| p.low_power())),
            "IsDefeated" => i64::from(house.is_defeated()),
            "IsHuman" => i64::from(house.is_human()),
            "TechLevel" => i64::from(house.tech_level()),
            // `Difficulty` (appendix 8.3): 0 easy, 1 normal, 2 hard. A
            // computer's native row is hardest first; a house a player
            // controls holds the campaign menu row itself (Easy is row 0),
            // as the global `Difficulty` reads it (`trigger_difficulty`).
            "Difficulty" => {
                let row = house.difficulty().table_index() as i64;
                if house.is_controlled_by_human(self.session.rule_policy()) {
                    row
                } else {
                    2 - row
                }
            }
            "ControlDomains" => self.ext_modules.claims().mask(index),
            "IgnorePrerequisites" => i64::from(u32::try_from(index).is_ok_and(|i| {
                self.ext_modules
                    .held()
                    .house_controls(i)
                    .ignore_prerequisites
            })),
            "InstantProduction" => u32::try_from(index).map_or(0, |i| {
                i64::from(self.ext_modules.held().house_controls(i).instant_production)
            }),
            "BuildTimeMultiplier" => modifiers::ModifierStore::house_build_time(self.houses, index),
            "Country" => match self
                .interner
                .try_resolve(house.house_type_id())
                .and_then(|name| self.rules.country_index(name))
            {
                Some(country) => type_ref(NAME_COUNTRY, u32::from(country.0)),
                None => return (0, Status::NotFound),
            },
            _ => return self.factory_property(id, name),
        };
        (value, Status::Ok)
    }

    /// Whether `candidate` passes every clause; `None` when a clause needs
    /// what is not kept yet. Clauses read like `get`, for the query's
    /// viewpoint; a reading that is not `Ok` fails its clause. A client
    /// reads them through its gate.
    fn passes(&self, candidate: i64, query: &Query) -> Result<Option<bool>, Invalid> {
        let view = if query.clauses.is_empty() {
            View::default()
        } else {
            self.query_view(query)?
        };
        for clause in &query.clauses {
            let (reading, status) = match (clause.subject, self.gate) {
                (ClauseSubject::Property(prop), None) => self.read_in(candidate, prop, view)?,
                (ClauseSubject::Property(prop), Some(gate)) => {
                    gate.clause_read(candidate, prop, view)?
                }
                (ClauseSubject::Var { var, subject }, gate) => {
                    let scope = if subject { candidate } else { 0 };
                    match gate {
                        None => self.read_var(scope, var)?,
                        Some(gate) => gate.clause_var(scope, var)?,
                    }
                }
            };
            if status != Status::Ok || !clause.op.holds(reading, clause.value) {
                return Ok(Some(false));
            }
        }
        Ok(Some(true))
    }

    /// `find` over objects, in creation (stable ID) order. An owner's come
    /// from the store's owner and category index; with a type, only from the
    /// categories that have a type of that name.
    fn find_objects(&self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        let wanted = match decode_ref(query.type_ref)? {
            None => None,
            Some(reference) => {
                let found = match reference {
                    Ref::Type {
                        kind: NAME_TECHNO_TYPE,
                        id,
                    } => i32::try_from(id)
                        .ok()
                        .and_then(|signed| self.techno_type(signed))
                        .map(|object| (id, object)),
                    _ => None,
                };
                Some(found.ok_or_else(|| {
                    Invalid(format!(
                        "{:#x} is not a TechnoType for an Objects query",
                        query.type_ref
                    ))
                })?)
            }
        };
        let owner = match query.owner {
            0 => None,
            owner => match self.house(owner)? {
                Some(owner) => Some(owner),
                None => return Ok((FindPage::default(), Status::Gone)),
            },
        };
        let centre = match query.area {
            Area::Map => None,
            Area::Circle { cell, .. } | Area::Rect { cell, .. } => match self.area_cell(cell)? {
                Some((x, y)) => Some((x as u16, y as u16)),
                None => return Ok((FindPage::default(), Status::NotFound)),
            },
        };
        let after = u64::try_from(query.after).unwrap_or(0);
        let store = &*self.entities;
        let mut owned: [&[u64]; 4] = [&[]; 4];
        if let Some(owner) = owner {
            let categories = [
                EntityCategory::Unit,
                EntityCategory::Infantry,
                EntityCategory::Structure,
                EntityCategory::Aircraft,
            ];
            for (list, category) in owned.iter_mut().zip(categories) {
                if wanted.is_none_or(|(_, object)| {
                    self.rules
                        .type_handle_in_category(category.into(), &object.id)
                        .is_some()
                }) {
                    // A production decision can afford only a small page.
                    // Exact building queries should pay for the requested
                    // type even when the house owns thousands of other buildings.
                    let ids = match (category, wanted) {
                        (EntityCategory::Structure, Some((_, object))) => self
                            .interner
                            .get(&object.id)
                            .map_or(&[][..], |kind| store.owned_building_ids(owner, kind)),
                        _ => store.owned_ids(owner, category),
                    };
                    *list = &ids[ids.partition_point(|&id| id < after)..];
                }
            }
        }
        let mut owned = merge_ascending(owned).filter_map(|id| Some((id, store.get(id)?)));
        let mut all = store.iter_sorted_from(after);
        let candidates: &mut dyn Iterator<Item = (u64, &GameEntity)> = match owner {
            Some(_) => &mut owned,
            None => &mut all,
        };
        let mut page = FindPage::default();
        for (id, entity) in candidates {
            if page.found.len() == cap {
                break;
            }
            // What a client cannot see is no candidate for it.
            if self.gate.is_some_and(|gate| !gate.lists(id as i64)) {
                if !page.skip(id as i64) {
                    break;
                }
                continue;
            }
            if !page.examine(id as i64, query) {
                break;
            }
            if centre.is_some_and(|(cx, cy)| !in_area(entity, query.area, cx, cy))
                || wanted.is_some_and(|(wanted, _)| {
                    self.interner
                        .type_handle(entity.type_ref(), self.rules)
                        .is_none_or(|handle| handle.0 != wanted)
                })
            {
                continue;
            }
            let reference = id as i64;
            match self.passes(reference, query)? {
                Some(true) => page.found.push((reference, reference)),
                Some(false) => {}
                None => return Ok((FindPage::default(), Status::Unsupported)),
            }
        }
        Ok((page, Status::Ok))
    }

    /// `find` over modifiers, in insertion (handle) order. Modifiers have no
    /// place, type or owner: a query with one answers `Unsupported`. Select
    /// an object's with a `Target = ref` clause.
    fn find_modifiers(&self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        if query.area != Area::Map || query.type_ref != 0 || query.owner != 0 {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        let mut page = FindPage::default();
        let after = u64::try_from(query.after).unwrap_or(0);
        for handle in self.ext_modules.modifiers().handles_from(after) {
            if page.found.len() == cap || !page.examine(handle as i64, query) {
                break;
            }
            let reference = handle as i64;
            match self.passes(reference, query)? {
                Some(true) => page.found.push((reference, reference)),
                Some(false) => {}
                None => return Ok((FindPage::default(), Status::Unsupported)),
            }
        }
        Ok((page, Status::Ok))
    }
}

impl Host<'_, '_> {
    /// `Health`: sets health without kill credit or damage events, clamped
    /// to the type's Strength. Writing 0 or less would kill without credit,
    /// which needs the death owner's credit-free path: it answers `Refused`.
    fn write_health(&mut self, id: u64, value: i64) -> Status {
        self.sim.set_object_health(id, value, self.rules)
    }

    /// `Owner`: ChangeOwner, as the stock change-house trigger action runs it
    /// on a live, placed object. A gone house answers `Gone`; an object in
    /// limbo answers `Refused`.
    fn write_owner(&mut self, id: u64, value: i64) -> Result<Status, Invalid> {
        let Some(Ref::House(_)) = decode_ref(value)? else {
            return Err(Invalid(format!("{value:#x} is not a house reference")));
        };
        let Some(house) = self.reader().house(value)? else {
            return Ok(Status::Gone);
        };
        let Some(status) = self.sim.entities().status(id) else {
            return Ok(Status::Gone);
        };
        if !status.is_object_alive() {
            return Ok(Status::Gone);
        }
        if !status.cell_marked() || status.in_limbo() {
            return Ok(Status::Refused);
        }
        self.sim.change_owner_with_rules(
            id,
            house,
            self.rules,
            self.overlay_registry,
            self.frame_effects,
        );
        Ok(Status::Ok)
    }

    /// `DoorOpen` (appendix 7.1): 1 draws a war factory's or gate's door
    /// open and 0 shut until -1 lets it show its own state; the door and
    /// what it lets through run on (`held::ActionHeld`). Other objects
    /// answer `Unsupported`.
    fn write_door(&mut self, id: u64, value: i64) -> Result<Status, Invalid> {
        let open = match value {
            -1 => None,
            0 => Some(false),
            1 => Some(true),
            // The object answers before the value does.
            _ => {
                return match self.sim.module_door_answer(id, self.rules) {
                    Status::Ok => Err(Invalid(format!("DoorOpen {value}"))),
                    answer => Ok(answer),
                };
            }
        };
        Ok(self.sim.set_module_door(id, open, self.rules))
    }

    /// `TurretFacing` (appendix 7.1, 0.6.14): starts the turret's turn to
    /// `value`, 0..=255, at its own rate and within `TurretTurnLimit`. A
    /// building's turret is its body facing. The next aim or idle return
    /// takes over once the turn is done. `Unsupported` without a turret.
    fn write_turret_facing(&mut self, id: u64, value: i64) -> Result<Status, Invalid> {
        let Ok(facing) = u8::try_from(value) else {
            return Err(Invalid(format!("TurretFacing {value}")));
        };
        let frame = self.sim.session().binary_frame();
        let (_, status) = {
            let reader = self.reader();
            let Some((entity, _)) = reader.entities.get_with_status(id) else {
                return Ok(Status::Gone);
            };
            reader.more_object_property(
                entity,
                reader.entities.status(id).unwrap_or_default(),
                "TurretFacing",
            )
        };
        if status == Status::Ok {
            self.sim.turn_module_turret(id, facing, frame);
        }
        Ok(status)
    }

    /// `ImageOverride` (appendix 7.1): 0 draws the object as itself; a
    /// TechnoType of its own category draws it as that type. A building,
    /// another category or a non-TechnoType answers `Refused`.
    fn write_image_override(&mut self, id: u64, value: i64) -> Result<Status, Invalid> {
        let image = match decode_ref(value)? {
            None => None,
            Some(Ref::Type { kind, id: type_id }) if kind == NAME_TECHNO_TYPE => {
                let Some(image) = i32::try_from(type_id)
                    .ok()
                    .and_then(|type_id| techno_type(self.rules, type_id))
                else {
                    return Ok(Status::NotFound);
                };
                Some(image)
            }
            Some(_) => return Ok(Status::Refused),
        };
        let Some(entity) = self.sim.entities().get(id) else {
            return Ok(Status::Gone);
        };
        let own = entity_object_type(self.sim.interner(), entity, self.rules);
        let fits = image.is_none_or(|image| {
            own.is_some_and(|own| {
                own.category == image.category
                    && own.category != crate::rules::object_type::ObjectCategory::Building
            })
        });
        if !fits {
            return Ok(Status::Refused);
        }
        self.sim
            .set_module_image(id, image.map(|image| image.id.clone()));
        Ok(Status::Ok)
    }

    /// `Rank`: VeterancyStruct's SetRookie/SetVeteran/SetElite; the next
    /// AI_Update sample announces a promotion as for a crate.
    fn write_rank(&mut self, id: u64, value: i64) -> Result<Status, Invalid> {
        use crate::sim::combat::veterancy::VeterancyRank;
        let rank = match value {
            0 => VeterancyRank::Rookie,
            1 => VeterancyRank::Veteran,
            2 => VeterancyRank::Elite,
            _ if self.sim.entities().get(id).is_none() => return Ok(Status::Gone),
            _ => return Err(Invalid(format!("rank {value} is not a Rank"))),
        };
        let Some(veterancy) = self.sim.veterancy_mut(id) else {
            return Ok(Status::Gone);
        };
        veterancy.set_rank(rank);
        Ok(Status::Ok)
    }
}

impl Reader<'_> {
    /// `find` over houses, in house array order. Houses have no place or
    /// type: a query with an area, type or owner answers `Unsupported`.
    fn find_houses(&self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        if query.area != Area::Map || query.type_ref != 0 || query.owner != 0 {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        let mut page = FindPage::default();
        let start = usize::try_from(query.after).unwrap_or(usize::MAX);
        for index in start..self.houses.order().len() {
            if page.found.len() == cap || !page.examine(index as i64, query) {
                break;
            }
            let reference = house_ref(index);
            match self.passes(reference, query)? {
                Some(true) => page.found.push((index as i64, reference)),
                Some(false) => {}
                None => return Ok((FindPage::default(), Status::Unsupported)),
            }
        }
        Ok((page, Status::Ok))
    }
}

/// Whether an object stands in a query area around cell (`cx`, `cy`):
/// within `radius` leptons of the cell's center, or in the rectangle of
/// cells from it.
fn in_area(entity: &GameEntity, area: Area, cx: u16, cy: u16) -> bool {
    let position = &entity.position;
    point_in_area(
        crate::sim::movement::ground_pose::position_world_xy(position),
        (i32::from(position.rx()), i32::from(position.ry())),
        area,
        cx,
        cy,
    )
}

/// [`in_area`] for a point at `x`, `y` leptons in cell `rx`, `ry`.
fn point_in_area([x, y]: [i32; 2], (rx, ry): (i32, i32), area: Area, cx: u16, cy: u16) -> bool {
    match area {
        Area::Map => true,
        Area::Circle { radius, .. } => {
            let dx = i64::from(x) - (i64::from(cx) * 256 + 128);
            let dy = i64::from(y) - (i64::from(cy) * 256 + 128);
            dx * dx + dy * dy <= i64::from(radius) * i64::from(radius)
        }
        Area::Rect { width, height, .. } => {
            let (rx, ry) = (i64::from(rx), i64::from(ry));
            let (cx, cy) = (i64::from(cx), i64::from(cy));
            (cx..cx + i64::from(width)).contains(&rx) && (cy..cy + i64::from(height)).contains(&ry)
        }
    }
}

/// A Red Alert 2 variable ID: global scope only, IDs 0..99 local, 100..149 global.
fn stock_variable(scope: i64, var: i32) -> Result<(bool, u32), Invalid> {
    if scope != 0 {
        return Err(Invalid(format!(
            "variable {var} has global scope, not {scope:#x}"
        )));
    }
    if LOCAL_VARS.contains(&var) {
        Ok((false, var as u32))
    } else if GLOBAL_VARS.contains(&var) {
        Ok((true, (var - GLOBAL_VARS.start) as u32))
    } else {
        Err(Invalid(format!("unknown variable {var}")))
    }
}

/// The holder of declared variable `var` that `scope` names (`None`
/// when gone); a wrong scope or unknown variable is invalid.
pub fn module_var_holder(
    entities: &EntityStore,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    scope: i64,
    var: i32,
) -> Result<Option<vars::Holder>, Invalid> {
    ext_modules.vars().holder(
        scope,
        var,
        |index| index < houses.order().len(),
        |id| entities.get(id).is_some(),
    )
}

/// The one variable writer for modules: `var_set` and the `SetVar`
/// action. Declared variables go to [`VarStore`]; Red Alert 2 variables
/// go through the trigger runtime's writer, which also resets the timers
/// of triggers waiting on the variable (events 27, 28, 36, 37), as map
/// actions do.
fn write_module_var(
    sim: &mut Simulation,
    scope: i64,
    var: i32,
    value: i64,
) -> Result<Status, Invalid> {
    if var >= FIRST_DECLARED_VAR {
        let holder =
            module_var_holder(sim.entities(), sim.houses(), sim.ext_modules(), scope, var)?;
        let Some(holder) = holder else {
            return Ok(Status::Gone);
        };
        // A change resets the `VariablePoll` timers waiting on it.
        sim.set_module_var(var, holder, value);
        return Ok(Status::Ok);
    }
    let (global, index) = stock_variable(scope, var)?;
    sim.set_scenario_variable(global, index as i32, value != 0);
    Ok(Status::Ok)
}

pub(crate) trait SimExtRuntime {
    fn install_ext_module_impl(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        bytes: &[u8],
    ) -> Result<(), String>;
    fn init_ext_slot(&mut self, rules: &RuleSet, position: usize) -> Result<(), String>;
    fn install_scenario_ext_modules_impl(
        &mut self,
        rules: &RuleSet,
        prepared: PreparedExtModules,
        rules_ini: IniFile,
    ) -> Result<(), String>;
    fn run_ext_module_phase_impl(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );
    fn call_ext_module(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        export: Export,
        budget: u64,
    ) -> Result<u64, Fault>;
    fn with_ext_module<R>(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        f: impl FnOnce(&mut SimModule, &mut Host<'_, '_>) -> R,
    ) -> R;
}

impl SimExtRuntime for Simulation {
    /// Loads a module and runs its `vera_init`. An error means the module
    /// cannot run and the match should not start (RFC section 3).
    fn install_ext_module_impl(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        bytes: &[u8],
    ) -> Result<(), String> {
        let module = load_bot(
            module_policy(self.ext_modules().claims(), source),
            bytes,
            source.limits(),
        )
        .map_err(|e| e.to_string())?;
        for slot in ext_slots(self.ext_modules()) {
            let (first, second) = match slot.source < source {
                true => (&slot.module, &module),
                false => (&module, &slot.module),
            };
            check_notify_collision(first, second)?;
        }
        let seed = self.session().seed();
        let position = insert_ext_slot(
            seed,
            self.ext_modules_mut(),
            source,
            None,
            module,
            FRAME_BUDGET,
            SEAT_BUDGET,
            0,
        );
        self.set_module_event_forwarding(true);
        self.init_ext_slot(rules, position)
    }

    /// Runs a new slot's `vera_init`; a fault removes the slot.
    fn init_ext_slot(&mut self, rules: &RuleSet, position: usize) -> Result<(), String> {
        ext_runtime_mut(self.ext_modules_mut()).last_log = None;
        let result = self.call_ext_module(
            rules,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default(),
            position,
            Export::Init,
            ONCE_BUDGET,
        );
        let last_log = ext_runtime_mut(self.ext_modules_mut()).last_log.take();
        match result {
            Ok(_) => Ok(()),
            Err(fault) => {
                ext_slots_mut(self.ext_modules_mut()).remove(position);
                declare_vars(self.ext_modules_mut());
                sync_active(self.ext_modules_mut());
                Err(stop_reason(
                    format!("vera_init {fault}"),
                    last_log.as_deref(),
                ))
            }
        }
    }

    /// Takes over a scenario's modules (RFC section 2), the selected mod's
    /// `rules.wasm` then the one the map embeds ([`PreparedExtModules`]).
    /// Those that ran `vera_init` and `on_rules` while `rules` were
    /// processed keep their state; the others run `vera_init` now, once
    /// every module's variables are declared. `rules_ini` is the merged
    /// rules text `rules_get` reads. Then the mod's INI triggers are built
    /// ([`ini_triggers`]). An error names the module or the INI section; the
    /// match must not start.
    fn install_scenario_ext_modules_impl(
        &mut self,
        rules: &RuleSet,
        prepared: PreparedExtModules,
        rules_ini: IniFile,
    ) -> Result<(), String> {
        if let Some(source) = prepared.missed_rules_stage() {
            return Err(format!(
                "the {source:?} module exports on_rules, which this way of loading cannot run"
            ));
        }
        let PreparedExtModules {
            policy,
            modules,
            log,
            notices,
            ini_triggers,
            ini,
        } = prepared;
        // Names the rules stage's `vera_init` calls registered; the other
        // modules register below.
        self.ext_modules_mut().adopt_ini_names(ini);
        for line in log {
            self.ext_modules_mut().keep_log(line);
        }
        for text in notices {
            log::warn!(target: "ext_module", "{text}");
            self.ext_modules_mut().keep_log(text.clone());
            self.post_module_notice(text);
        }
        self.ext_modules_mut()
            .adopt_policy(policy.controller, policy.automation_allowed);
        if !modules.is_empty() {
            self.ext_modules_mut().keep_rules_ini(rules_ini);
            // Client modules hear the forwarded events ([`client_outbox`]).
            self.set_module_event_forwarding(true);
        }
        let mut uninitialized = Vec::new();
        for prepared in modules {
            let source = prepared.source;
            let seed = self.session().seed();
            insert_ext_slot(
                seed,
                self.ext_modules_mut(),
                source,
                prepared.name,
                prepared.module,
                policy.budget_of(source),
                policy.seat_budget_of(source),
                prepared.memory_seats,
            );
            if !prepared.initialized {
                uninitialized.push(source);
            }
        }
        for source in uninitialized {
            let position = ext_slots(self.ext_modules())
                .iter()
                .position(|slot| slot.source == source)
                .ok_or_else(|| format!("the {source:?} module was not installed"))?;
            let label = module_label(
                source,
                ext_slots(self.ext_modules())[position].name.as_deref(),
            );
            self.init_ext_slot(rules, position)
                .map_err(|e| format!("{label}: {e}"))?;
        }
        // The mod's INI triggers, once their modules can answer names.
        self.install_ini_triggers_impl(rules, &ini_triggers)
            .map_err(|e| format!("the mod's rulesmd.ini: {e}"))
    }

    /// The module phase: modifiers whose time is up expire, timed
    /// conversions whose time is up revert, kept animations whose time is
    /// up or whose object went are destroyed, and `Timer` triggers whose
    /// period ends fire, then each enabled module in order
    /// gets its `on_scenario_start` once, its client messages
    /// (`on_message`, [`messages`]), its queued event records
    /// (`on_events`), then `on_frame` (RFC section 5).
    fn run_ext_module_phase_impl(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session().binary_frame();
        // Each claimed seat adds its budget for this frame (RFC 15.4, 6i).
        for index in 0..ext_slots(self.ext_modules()).len() {
            let source = ext_slots(self.ext_modules())[index].source;
            let seats = self.ext_modules().claimed_seats(source) as u64;
            let slot = &mut ext_slots_mut(self.ext_modules_mut())[index];
            slot.frame_budget = slot.base_budget + seats * slot.seat_budget;
        }
        self.expire_module_modifiers(rules, frame_effects);
        // The `ProductionAllowed` step: once per frame, before any module
        // runs (`decide`).
        self.decide_production_allowed(rules);
        self.revert_ext_module_conversions(rules, frame_effects);
        self.maintain_ext_module_anims(rules);
        self.step_ext_module_routines(rules, overlay_registry, frame_effects);
        self.fire_deferred_module_triggers(rules, frame_effects);
        self.poll_module_events(rules, frame_effects);
        self.raise_module_timers(rules, frame_effects);
        self.ext_modules_mut().messages_mut().prune(frame);
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        offline_async::drive(self, rules);
        for index in 0..ext_slots(self.ext_modules()).len() {
            if ext_slots(self.ext_modules())[index].disabled.is_some() {
                continue;
            }
            #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
            if ext_slots(self.ext_modules())[index].module.bytes() == ASYNC_SLOT_MARKER
                && matches!(ext_slots(self.ext_modules())[index].source, ModuleSource::Bot(seat)
                    if ext_runtime(self.ext_modules()).is_some_and(|rt| rt.async_workers.contains_key(&seat)))
            {
                continue;
            }
            if !ext_slots(self.ext_modules())[index].started {
                ext_slots_mut(self.ext_modules_mut())[index].started = true;
                // The INI start records come first and share the one-time
                // budget (RFC 0001 section 6h).
                let used = match self.deliver_ini_start_records(
                    rules,
                    overlay_registry,
                    frame_effects,
                    index,
                    ONCE_BUDGET,
                ) {
                    Ok(used) => used,
                    Err(fault) => {
                        disable_ext_module(self, index, Export::Events, fault);
                        continue;
                    }
                };
                let Some(left) = ONCE_BUDGET.checked_sub(used).filter(|&left| left > 0) else {
                    disable_ext_module(self, index, Export::ScenarioStart, Fault::Budget);
                    continue;
                };
                if let Err(fault) = self.call_ext_module(
                    rules,
                    overlay_registry,
                    frame_effects,
                    index,
                    Export::ScenarioStart,
                    left,
                ) {
                    disable_ext_module(self, index, Export::ScenarioStart, fault);
                    continue;
                }
            }
            let messaged = match self.deliver_ext_module_messages(
                rules,
                overlay_registry,
                frame_effects,
                index,
            ) {
                Ok(called) => called,
                Err(fault) => {
                    disable_ext_module(self, index, Export::Message, fault);
                    continue;
                }
            };
            if let Err(fault) = self.deliver_ext_module_events(
                rules,
                overlay_registry,
                frame_effects,
                index,
                messaged,
            ) {
                disable_ext_module(self, index, Export::Events, fault);
                continue;
            }
            // Every frame, whatever the calls before it used.
            let budget = ext_slots(self.ext_modules())[index].frame_budget;
            match self.call_ext_module(
                rules,
                overlay_registry,
                frame_effects,
                index,
                Export::Frame,
                budget,
            ) {
                Ok(ops) => {
                    let slot = &mut ext_slots_mut(self.ext_modules_mut())[index];
                    slot.charge_frame_ops(frame, ops);
                    slot.last_frame_ops = ops;
                }
                Err(fault) => disable_ext_module(self, index, Export::Frame, fault),
            }
        }
        if self.ext_modules().recorded_bots().playing() {
            recorded::deliver(self, rules, overlay_registry, frame_effects);
        }
        clear_stopped_bot_house_queues(self, rules, frame_effects);
        // This frame's share of every module's memory digests, a stopped
        // module's frozen memory included (RFC 15.1, item 7).
        for slot in ext_slots_mut(self.ext_modules_mut()) {
            let module = &slot.module;
            slot.digests
                .refresh(module.memory_len(), frame, |at, page| {
                    module.read_memory(at, page)
                });
        }
    }

    /// Calls one module.
    fn call_ext_module(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        export: Export,
        budget: u64,
    ) -> Result<u64, Fault> {
        self.with_ext_module(
            rules,
            overlay_registry,
            frame_effects,
            index,
            |module, host| module.call(export, budget, host),
        )
    }

    /// Runs `f` on module `index` and its host. The module's slot leaves the
    /// slot list meanwhile and goes back to `index` after, so the host
    /// reaches the whole simulation while the module is out of reach (RFC
    /// section 5, "No reentry"): what the call reaches finds no slot for it
    /// (its decision links are skipped, `triggers::with_module_host` serves
    /// a placeholder), but the other module's slot stays, so a decision the
    /// call causes still asks that module's links. Such a nested call is
    /// read-only (`on_decide`), so it raises nothing that could call back.
    /// The merged rules text is lent to the outermost call only.
    fn with_ext_module<R>(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        f: impl FnOnce(&mut SimModule, &mut Host<'_, '_>) -> R,
    ) -> R {
        let mut slot = ext_slots_mut(self.ext_modules_mut()).remove(index);
        let calling = bots::CallingBot::of(&slot);
        let pushed = calling.is_some();
        ext_runtime_mut(self.ext_modules_mut())
            .calling
            .extend(calling);
        let rules_ini = self.ext_modules_mut().lend_rules_ini();
        let source = slot.source;
        let mut host = Host {
            sim: self,
            rules,
            overlay_registry,
            frame_effects,
            rng: &mut slot.rng,
            source,
            name: slot.name.as_deref(),
            orders: &mut slot.orders,
            rules_ini: rules_ini.as_ref(),
        };
        let result = f(&mut slot.module, &mut host);
        // Nested calls put their slots back before returning, and no call
        // removes a slot for good, so `index` is where this one was.
        let at = index.min(ext_slots(self.ext_modules()).len());
        ext_slots_mut(self.ext_modules_mut()).insert(at, slot);
        if pushed {
            ext_runtime_mut(self.ext_modules_mut()).calling.pop();
        }
        self.ext_modules_mut().return_rules_ini(rules_ini);
        result
    }
}

/// [`Slot::code_digest`]: the SHA-256 of a bot's bytes.
fn bot_code_digest(source: ModuleSource, module: &SimModule) -> Option<[u8; 32]> {
    source
        .is_bot()
        .then(|| crate::util::sha256::sha256_bytes(module.bytes()))
}

/// Puts a loaded module in its run-order slot and takes its variable
/// declarations; returns the slot index.
fn insert_ext_slot(
    seed: u64,
    ext_modules: &mut crate::sim::ext_modules::ExtModules,
    source: ModuleSource,
    name: Option<String>,
    module: SimModule,
    frame_budget: u64,
    seat_budget: u64,
    memory_seats: usize,
) -> usize {
    // The module's own stream (RFC section 4): from the scenario seed and
    // the slot, so module draws never move a native stream.
    let rng = SimRng::new(seed ^ (0x5645_5241_0000_0000 | source.tag()));
    let position = ext_slots(ext_modules).partition_point(|s| s.source <= source);
    ext_slots_mut(ext_modules).insert(
        position,
        Slot {
            source,
            name: name.map(std::sync::Arc::from),
            code_digest: bot_code_digest(source, &module),
            module,
            rng,
            started: false,
            disabled: None,
            last_frame_ops: 0,
            frame_budget,
            base_budget: frame_budget,
            seat_budget,
            memory_seats,
            budget_frame: 0,
            frame_ops_used: 0,
            decide_ops_used: 0,
            defeat_ops_used: 0,
            orders: Vec::new(),
            // Each page is digested when its turn comes.
            digests: PageDigests::default(),
        },
    );
    declare_vars(ext_modules);
    sync_active(ext_modules);
    position
}

/// The policy the host chose for `source`'s seat; every module but a bot has
/// the ordinary one.
fn module_policy(claims: &claims::DomainClaims, source: ModuleSource) -> BotSeatPolicy {
    match source {
        ModuleSource::Bot(seat) => claims.bot_policy_of_seat(seat).unwrap_or_default(),
        _ => BotSeatPolicy::Compatibility,
    }
}

/// Loads a module for a seat of `policy`. Only a standard player's guest gets
/// the Copilot imports; every other module loads exactly as `rules.wasm` does.
fn load_bot(
    policy: BotSeatPolicy,
    bytes: &[u8],
    limits: vera20k_wasm_ext::Limits,
) -> Result<SimModule, vera20k_wasm_ext::LoadError> {
    match policy {
        BotSeatPolicy::StandardPlayer => SimModule::load_copilot(bytes, limits),
        BotSeatPolicy::Compatibility => SimModule::load(bytes, limits),
    }
}

/// Instantiates the modules a save carried and puts back their state.
/// An error means this game cannot continue the save.
pub fn restore_ext_modules(
    session: &crate::sim::scenario_session::ScenarioSession,
    entities: &mut EntityStore,
    houses: &mut crate::sim::houses::Houses,
    triggers: &mut TriggerRuntime,
    ext_modules: &mut crate::sim::ext_modules::ExtModules,
) -> Result<(), String> {
    let slots = ext_modules.take_pending_slots();
    // Pre-A4 active markers have no guest or checkpoint; never run them
    // as synchronous AI. Stopped markers can retain their disabled status.
    if slots.iter().any(|saved| saved.bytes.as_slice() == ASYNC_SLOT_MARKER
        && (saved.disabled.is_none() || !saved.orders.is_empty() || !saved.source.is_bot())) {
        return Err("legacy async marker has no restorable checkpoint".into());
    }
    for saved in &slots {
        if (saved.bytes.starts_with(ASYNC_CHECKPOINT_PREFIX) || saved.bytes.as_slice() == ASYNC_SLOT_MARKER)
            && slots.iter().filter(|other| other.source == saved.source).count() != 1 {
            return Err("duplicate saved async module source".into());
        }
    }
    for saved in slots {
        let limits = saved.source.limits().with_seats(saved.memory_seats);
        let is_checkpoint = saved.bytes.starts_with(ASYNC_CHECKPOINT_PREFIX);
        let module = if is_checkpoint {
            #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
            {
                let marker = SimModule::load(ASYNC_SLOT_MARKER, limits)
                    .map_err(|e| format!("async marker: {e}"))?;
                let (seat, controller) = offline_async::restore_controller(session, houses, ext_modules.claims(), &saved)?;
                ext_runtime_mut(ext_modules).async_workers.insert(seat, controller);
                marker
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
            { return Err("offline async checkpoints are unavailable on this platform".into()); }
        } else {
            match module_policy(ext_modules.claims(), saved.source) {
                BotSeatPolicy::StandardPlayer => {
                    SimModule::restore_copilot(&saved.bytes, limits, &saved.state)
                }
                BotSeatPolicy::Compatibility => {
                    SimModule::restore(&saved.bytes, limits, &saved.state)
                }
            }
                .map_err(|e| format!("{:?} module: {e}", saved.source))?
        };
        ext_slots_mut(ext_modules).push(Slot {
            source: saved.source,
            name: saved.name.map(std::sync::Arc::from),
            code_digest: bot_code_digest(saved.source, &module),
            module,
            rng: if is_checkpoint {
                SimRng::new(session.seed() ^ (0x5645_5241_0000_0000 | saved.source.tag()))
            } else { saved.rng },
            started: !is_checkpoint && saved.started,
            disabled: saved.disabled,
            last_frame_ops: saved.last_frame_ops,
            frame_budget: saved.frame_budget.clamp(1, FRAME_BUDGET),
            base_budget: saved.frame_budget.clamp(1, FRAME_BUDGET),
            seat_budget: saved.seat_budget.min(SEAT_BUDGET),
            memory_seats: saved.memory_seats,
            budget_frame: 0,
            frame_ops_used: 0,
            decide_ops_used: 0,
            defeat_ops_used: 0,
            orders: saved.orders,
            // As saved, also none before the first module phase: what
            // the running game has.
            digests: saved.digests,
        });
    }
    declare_vars(ext_modules);
    sync_active(ext_modules);
    // The saved factory rates already hold the house factors; this only
    // rebuilds the caches.
    ext_modules.refresh_modifier_caches(&mut *entities, &mut *houses);
    // The seats follow the saved claims; their sight maps are in the fog.
    // A save older than seat sight holds no map for a claimed house: the
    // end of the load admits it (`Simulation::admit_unmapped_module_seats`),
    // once the map and the objects are back.
    claims::sync_module_seats(houses, ext_modules.claims());
    if !ext_slots(ext_modules).is_empty() {
        triggers.set_client_forwarding(true);
    }
    Ok(())
}

/// Why a module stopped before the match started, with `last_log`, the last
/// line it logged in the call that stopped. The TypeScript SDK logs
/// `abort: <message> at <file>:<line>:<column>` just before it traps, and
/// this text is all the players see: no log line reaches their message list
/// before the match starts. The line is quoted with its control characters
/// escaped, at most [`SHOWN_LOG_CHARS`] characters once escaped.
fn stop_reason(reason: String, last_log: Option<&str>) -> String {
    let Some(line) = last_log else {
        return reason;
    };
    let mut width = 0;
    let cut: String = line
        .chars()
        .take_while(|c| {
            width += c.escape_debug().len();
            width <= SHOWN_LOG_CHARS
        })
        .collect();
    format!("{reason}; its last log line: {cut:?}")
}

/// The native AI plays a stopped bot's house (RFC 0001 6j). Each frame, a
/// house queue there whose product its commander did not order goes,
/// refunded as a cancel refunds it
/// (`production::abandon_uncommanded_house_queues`): the VERA AI commander
/// delivers only what it ordered and would wait behind it. A bot stops only
/// in the module phase, as it decides nothing, so what it left goes the frame
/// it stops; a build it queued behind one of the commander's goes once it
/// leads its queue. A house whose `Production` is still claimed is left
/// alone: a save from before 0.5.3 keeps a stopped bot's claims.
fn clear_stopped_bot_house_queues(
    sim: &mut Simulation,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    let claims = sim.ext_modules().claims();
    let stopped = ext_slots(sim.ext_modules())
        .iter()
        .filter(|slot| slot.disabled.is_some())
        .filter_map(|slot| match slot.source {
            ModuleSource::Bot(seat) => Some(seat),
            _ => None,
        });
    let houses: Vec<_> = stopped
        .chain(sim.ext_modules().recorded_bots().stopped().iter().copied())
        .filter_map(|seat| claims.bot_house(seat))
        .filter(|&index| claims.mask(index) & vera20k_wasm_ext::DOMAIN_PRODUCTION == 0)
        .filter_map(|index| sim.houses().order().get(index).copied())
        .collect();
    for owner in houses {
        crate::sim::production::abandon_uncommanded_house_queues(sim, rules, owner, frame_effects);
    }
}

/// Stops a module for good. Its completed effects stay (RFC section 3).
pub fn disable_ext_module(sim: &mut Simulation, index: usize, export: Export, fault: Fault) {
    let frame = sim.session().binary_frame();
    let slot = &mut ext_slots_mut(sim.ext_modules_mut())[index];
    let reason = match slot.source {
        ModuleSource::Bot(_) => format!(
            "{} stopped in {}: {fault}; the native AI takes over its house",
            module_label(slot.source, slot.name.as_deref()),
            export.name()
        ),
        source => format!("{source:?} module stopped in {}: {fault}", export.name()),
    };
    log::warn!(target: "ext_module", "{reason}");
    slot.disabled = Some(reason.clone());
    // Its queued orders, triggers and queued records go with it (RFC
    // section 3).
    let source = slot.source;
    let cancelled = ingress::cancelled_orders(source, frame, std::mem::take(&mut slot.orders));
    for receipt in cancelled {
        ext_runtime_mut(sim.ext_modules_mut()).receipt_journal.push(receipt);
    }
    // Its house domain claims; the native AI takes them back (RFC 6i).
    // The seats stay seats (`claims::SEAT_SIGHT`), so the seat list does
    // not change here; a house claimed earlier in this object pass is
    // seated, with its sight, at the pass's end (`settle_module_seats`).
    // A bot's too: the native AI plays on for its seat, so a match between
    // bots ends even when one stops; the house stays the bot seat's, so no
    // other module claims it, and the phase's end clears the house queues
    // the bot left (`clear_stopped_bot_house_queues`, RFC 0001 6j).
    sim.ext_modules_mut()
        .recorded_bots_mut()
        .capture(source, || BotOperation::Stop {
            reason: reason.chars().take(256).collect(),
        });
    sim.retire_ext_module_source(source, reason);
}
