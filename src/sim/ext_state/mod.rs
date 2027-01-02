// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure state, ABI data types, and runtime hook slots for Wasm extension
//! modules (`ExtModules`), living in `vera20k-sim` with zero Wasm runtime or
//! compiler dependencies.
//!
//! The Wasm execution runtime, host imports, and module loader live above
//! `vera20k-sim` in `vera20k-sim-ext` (`src/sim/ext_modules/`).

use std::any::Any;
use std::hash::{Hash, Hasher};

use vera20k_wasm_ext_abi::{ModuleState, PAGE_BYTES};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandEnvelope, CommandRefusal, CommandSender};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::{FrameEffects, Simulation};

pub use vera20k_sim_world::sim::ext_state::ext_state_state::ModuleSource;

pub mod claims;
pub mod client_outbox;
pub mod control;
pub mod decide;
pub mod event_types;
pub mod held;
pub mod ini_names;
pub mod messages;
pub mod modifiers;
pub mod motion;
pub mod order_types;
pub mod paths;
pub mod projectiles;
pub mod recorded;
pub mod routines;
pub mod unit_ai;
pub mod vars;

pub use claims::{module_claims, seat_bot_houses, seat_mod_ai_houses};
pub(crate) use client_outbox::CLIENT_FORWARDED_EVENTS;
pub use client_outbox::{ClientNotify, ClientOutbox, ClientSimEvent};
pub(crate) use control::{
    crush_allowed_ask, deploy_allowed_ask, destination_set_answer, destination_set_ask,
    fire_allowed_ask, harvest_cell_answer, harvest_cell_ask, module_decides_deploy,
    module_target_before, retaliate_ask, target_changed_answer, target_changed_ask,
};
pub(crate) use decide::{
    CommandAdmission, command_admission, command_allowed_asks, defeat_ask,
    module_grants_production, module_refuses_production, obeying_actors, production_queued_ask,
};
pub use decide::{DecideAsk, Decided};
pub(crate) use event_types::ModuleShot;
/// Captured own-actor ownership/type and observable target cell for a real
/// F3 errand effect event. Captured before the effect mutates/removes the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ErrandEffectMeta {
    pub(crate) house_index: u32,
    pub(crate) type_id: i32,
    pub(crate) cell: (u16, u16),
}

impl ErrandEffectMeta {
    /// Capture the own actor facts and target observability for one real
    /// errand effect event. Returns None unless the actor exists and the target
    /// exists as itself/own or as a currently visible non-disguised object for
    /// the actor owner: hidden/foreign target IDs are never published.
    pub(crate) fn capture(
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        alliances: &HouseAlliances,
        fog: &FogState,
        terrain: Option<&ResolvedTerrainGrid>,
        rules: &RuleSet,
        actor: u64,
        target: u64,
    ) -> Option<Self> {
        let actor_entity = entities.get(actor)?;
        let owner = actor_entity.owner();
        let house_index = u32::try_from(houses.index_of(owner)?).ok()?;
        let handle = interner.type_handle(actor_entity.type_ref(), rules)?;
        let type_id = i32::try_from(handle.0).ok()?;
        let (target_entity, target_status) = entities.get_with_status(target)?;
        if target_entity.owner() != owner
            && (!crate::sim::world::object_seen_by(
                interner,
                session,
                houses,
                fog.simulation_sight(owner),
                alliances,
                terrain,
                rules,
                target_entity,
                entities.cloak(target_entity.stable_id()),
                target_status,
            ) || target_entity.is_disguised_to(owner, Some(fog), Some(alliances), interner))
        {
            return None;
        }
        Some(Self {
            house_index,
            type_id,
            cell: (target_entity.position.rx(), target_entity.position.ry()),
        })
    }
}

pub use event_types::{ModuleEvent, ModuleOffer};
pub(crate) use event_types::{
    module_bridge_offers, raise_module_global_stock_event, raise_module_line_events,
    raise_module_super_weapon_launched,
};
pub use held::{ext_module_door, ext_module_image, ext_module_images};
pub(crate) use held::{ext_module_forbids, ext_module_ignores_prerequisites};
pub use modifiers::{Modifier, ModifierOp, ModifierStore, Stat};
pub(crate) use motion::module_motion_active;
pub use order_types::{MAX_ORDERS_PER_FRAME, MAX_UNITS_PER_FRAME, PendingOrder};
pub(crate) use paths::{
    approach_point_answer, approach_point_ask, path_found_answer, path_found_ask,
};
pub(crate) use unit_ai::{idle_mission_answer, idle_mission_ask};
pub use vars::{FIRST_DECLARED_VAR, VarStore, VarValues};

/// The frame budget B at most and the mod module's default (RFC 15.4,
/// 0.0.21; open question 7): the limit of one call, and the frame's use
/// past which no further batch starts. A frame stays below 3B plus the
/// decision pools (RFC section 5). Claimed seats add [`SEAT_BUDGET`] each.
pub const FRAME_BUDGET: u64 = 500_000;
/// A map module's default budget (RFC 15.4).
pub const MAP_FRAME_BUDGET: u64 = 100_000;
/// What each claimed seat adds by default, and at most (RFC 15.4, 6i).
pub const SEAT_BUDGET: u64 = 500_000;
/// A configured budget below this refuses the match (RFC 15.4).
pub const MIN_BUDGET: u64 = 20_000;
/// Operations for each one-time call: `vera_init` and `on_scenario_start`.
pub const ONCE_BUDGET: u64 = 5_000_000;
/// A bot module's operations per frame, the same for every bot and never
/// configured (RFC 0001 6j, 15.4).
pub const BOT_FRAME_BUDGET: u64 = 500_000;

/// Module log lines kept for `take_log`; older ones are dropped, so a
/// chatty module cannot grow memory over a match.
pub const LOG_KEPT: usize = 256;

/// Reference kinds (appendix "References"): bits 48..52 of a reference.
pub const REF_KIND_SHIFT: u32 = 48;
const REF_TYPE: i64 = 1;
const REF_CELL: i64 = 2;
pub const REF_WAYPOINT: i64 = 3;
pub const REF_GLOBAL: i64 = 4;

/// Provisional house reference: kind 0 with bit 47 set over the house array
/// index. Houses here have no creation serial (the RFC's appendix
/// "References" puts them on the objects' counter). It stays so: the houses
/// exist before the first object, so serials for them would renumber every
/// object of every game, modules or not, and change the state hash of stock
/// play and the meaning of serials in saves and replays already made; and the
/// Rust SDK's `House::from_index`, which builds the reference without a host
/// call, would need one. What the RFC asks of a house handle holds here as
/// well: it is unique against every serial (a match allocates far fewer than
/// 2^47), it never expires, and the house array is fixed for a match.
pub const HOUSE_REF_BIT: i64 = 1 << 47;

#[inline]
pub const fn house_ref(index: usize) -> i64 {
    HOUSE_REF_BIT | index as i64
}

/// Superweapon references: bit 46 over (house index << 16) | the
/// `[SuperWeaponTypes]` index (`supers`). A House's Supers are fixed for
/// the match, so for the reasons given at [`HOUSE_REF_BIT`] they stay off
/// the creation counter as well; unique against every serial (far below
/// 2^46) and every house reference (bit 47 clear).
const SUPER_REF_BIT: i64 = 1 << 46;

#[inline]
pub const fn super_ref(house: usize, index: usize) -> i64 {
    SUPER_REF_BIT | ((house as i64) << 16) | index as i64
}

/// Trigger and modifier handles: kind 0 with bit 45 set over
/// `(frame << 16) | n`, `n` counting the handles made in that frame
/// ([`Simulation::allocate_module_handle`]). They come from no object's
/// counter: a handle drawn from it would renumber every object made after
/// it, and objects' serials steer play (an object's random draws in its
/// turn come from a stream its serial keys, `SimRng`'s turn streams), so a
/// module that only watches, such as a bot with a `Killed` trigger, would
/// play a different match. Unique against every serial (far below 2^45)
/// and every house and superweapon reference (bits 47 and 46 clear), and
/// ascending in creation order, the order the trigger and modifier stores
/// keep.
pub const MODULE_HANDLE_BIT: u64 = 1 << 45;
/// Bits of a module handle below its frame: handles one frame can make.
const MODULE_HANDLE_FRAME_SHIFT: u32 = 16;

/// A type reference: name kind and ID.
#[inline]
pub const fn type_ref(kind: i32, id: u32) -> i64 {
    (REF_TYPE << REF_KIND_SHIFT) | ((kind as i64) << 32) | id as i64
}

/// A cell reference, in cells.
#[inline]
pub const fn cell_ref(x: u16, y: u16) -> i64 {
    (REF_CELL << REF_KIND_SHIFT) | ((x as i64) << 16) | y as i64
}

/// How often a bot helped its own house (RFC 0001 6j) with the calls that
/// change its economy or production rules, for headless evaluations
/// (`sim-bench --bot`) to show what a result rests on. Only calls that
/// returned `Ok` count, and of the writes only those of a non-zero value. Neither saved nor hashed: a loaded game counts
/// from its load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BotHelp {
    /// `AddMoney` actions on its house.
    pub add_money: u64,
    /// The credits those actions asked for, a negative amount subtracting.
    pub add_money_credits: i64,
    /// `set` of `IgnorePrerequisites` to 1 on its house.
    pub ignore_prerequisites: u64,
    /// `set` of `InstantProduction` to a non-zero mask on its house.
    pub instant_production: u64,
}

/// One module as a save holds it.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedSlot {
    pub source: ModuleSource,
    /// `Slot::name`, a bot's file name.
    #[serde(default)]
    pub name: Option<String>,
    pub bytes: Vec<u8>,
    pub state: ModuleState,
    pub rng: SimRng,
    pub started: bool,
    pub disabled: Option<String>,
    pub last_frame_ops: u64,
    /// The base budget (`Slot::base_budget`).
    #[serde(default = "default_frame_budget")]
    pub frame_budget: u64,
    #[serde(default = "default_seat_budget")]
    pub seat_budget: u64,
    #[serde(default)]
    pub memory_seats: usize,
    #[serde(default)]
    pub orders: Vec<order_types::PendingOrder>,
    /// Saved so a loaded game hashes what the running one does. Without
    /// any, each page's is 0 until its turn, as for a new page.
    #[serde(default)]
    pub digests: PageDigests,
}

const fn default_frame_budget() -> u64 {
    FRAME_BUDGET
}

const fn default_seat_budget() -> u64 {
    SEAT_BUDGET
}

/// Frames for the digest rotation to visit every page (RFC 15.1, item 7).
const DIGEST_ROTATION: usize = 15;

/// One XXH32 digest per 64 KiB page of a module's memory, as far as
/// it has grown (`memory.size`), for the state hash and the multiplayer
/// checksum (RFC 15.1, item 7). [`PageDigests::refresh`] runs once a frame
/// at the end of the module phase: it digests the pages whose index is the
/// frame modulo 15; the others keep their digest, and a new page's is 0
/// until its turn. The page count is in the digests' length, so growth shows
/// at once. A divergence that lasts until its page's turn shows within 15
/// frames, and no frame digests more than a fifteenth of the memory, also
/// when it grows. Every machine refreshes the same pages on the same frames,
/// so the digests agree wherever the memory does.
/// A derived cache of the memory, saved with it (`SavedSlot::digests`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PageDigests(pub Vec<u32>);

impl PageDigests {
    /// Every page of `memory` digested now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(memory: &[u8]) -> Self {
        Self(memory.chunks(PAGE_BYTES).map(page_digest).collect())
    }

    /// Digests this frame's share of a memory of `len` bytes (see the type),
    /// copying only the pages due with `read(offset, page)`: a browser
    /// module's memory lives outside the engine's.
    pub fn refresh(
        &mut self,
        len: usize,
        frame: u32,
        mut read: impl FnMut(usize, &mut [u8]) -> bool,
    ) {
        const PAGE: usize = PAGE_BYTES;
        self.0.resize(len / PAGE, 0);
        let phase = frame as usize % DIGEST_ROTATION;
        let mut page = vec![0u8; PAGE];
        for (index, digest) in self
            .0
            .iter_mut()
            .enumerate()
            .skip(phase)
            .step_by(DIGEST_ROTATION)
        {
            if read(index * PAGE, &mut page) {
                *digest = page_digest(&page);
            }
        }
    }

    /// The digests as bytes, page order.
    pub fn bytes(&self) -> impl Iterator<Item = u8> + '_ {
        self.0.iter().flat_map(|digest| digest.to_le_bytes())
    }
}

/// XXH32 with seed 0, which reads the page by little-endian words (RFC
/// 15.1, item 7; <https://github.com/Cyan4973/xxHash/blob/dev/doc/xxhash_spec.md>).
pub fn page_digest(page: &[u8]) -> u32 {
    const P: [u32; 5] = [
        0x9E37_79B1,
        0x85EB_CA77,
        0xC2B2_AE3D,
        0x27D4_EB2F,
        0x1656_67B1,
    ];
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let round = |lane: u32, bytes: &[u8]| {
        lane.wrapping_add(word(bytes).wrapping_mul(P[1]))
            .rotate_left(13)
            .wrapping_mul(P[0])
    };
    let mut stripes = page.chunks_exact(16);
    let mut h = if page.len() < 16 {
        P[4]
    } else {
        let mut lanes = [P[0].wrapping_add(P[1]), P[1], 0, 0u32.wrapping_sub(P[0])];
        for stripe in &mut stripes {
            lanes = [
                round(lanes[0], &stripe[..4]),
                round(lanes[1], &stripe[4..8]),
                round(lanes[2], &stripe[8..12]),
                round(lanes[3], &stripe[12..]),
            ];
        }
        lanes[0]
            .rotate_left(1)
            .wrapping_add(lanes[1].rotate_left(7))
            .wrapping_add(lanes[2].rotate_left(12))
            .wrapping_add(lanes[3].rotate_left(18))
    };
    h = h.wrapping_add(page.len() as u32);
    let mut words = stripes.remainder().chunks_exact(4);
    for bytes in &mut words {
        h = h
            .wrapping_add(word(bytes).wrapping_mul(P[2]))
            .rotate_left(17)
            .wrapping_mul(P[3]);
    }
    for &byte in words.remainder() {
        h = h
            .wrapping_add(u32::from(byte).wrapping_mul(P[4]))
            .rotate_left(11)
            .wrapping_mul(P[0]);
    }
    h = (h ^ (h >> 15)).wrapping_mul(P[1]);
    h = (h ^ (h >> 13)).wrapping_mul(P[2]);
    h ^ (h >> 16)
}

/// 32-bit FNV-1a over `bytes`.
pub fn fnv1a(bytes: impl Iterator<Item = u8>) -> u32 {
    bytes.fold(0x811C_9DC5u32, |digest, byte| {
        (digest ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Sized wrapper around `&mut dyn Hasher` so `Hash::hash` works across crate
/// boundaries via `ExtRuntimeBackend::hash_slots`. It forwards every write,
/// so a value hashes through it exactly as into the hasher itself: the state
/// hasher mixes integers (lengths included) as 64-bit words, the same on
/// every platform, where `write` would take `usize` at its native width.
pub struct DynHasher<'a>(pub &'a mut dyn Hasher);

impl Hasher for DynHasher<'_> {
    fn finish(&self) -> u64 {
        self.0.finish()
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
    }

    fn write_u8(&mut self, value: u8) {
        self.0.write_u8(value);
    }

    fn write_u16(&mut self, value: u16) {
        self.0.write_u16(value);
    }

    fn write_u32(&mut self, value: u32) {
        self.0.write_u32(value);
    }

    fn write_u64(&mut self, value: u64) {
        self.0.write_u64(value);
    }

    fn write_u128(&mut self, value: u128) {
        self.0.write_u128(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.0.write_usize(value);
    }

    fn write_i8(&mut self, value: i8) {
        self.0.write_i8(value);
    }

    fn write_i16(&mut self, value: i16) {
        self.0.write_i16(value);
    }

    fn write_i32(&mut self, value: i32) {
        self.0.write_i32(value);
    }

    fn write_i64(&mut self, value: i64) {
        self.0.write_i64(value);
    }

    fn write_i128(&mut self, value: i128) {
        self.0.write_i128(value);
    }

    fn write_isize(&mut self, value: isize) {
        self.0.write_isize(value);
    }
}

/// Live Wasm slot store plugged into [`ExtModules`] by `vera20k-sim-ext`.
pub trait ExtRuntimeBackend: Send + Sync {
    fn is_empty(&self) -> bool;
    fn status(&self) -> Vec<(ModuleSource, Option<String>)>;
    fn last_frame_ops(&self) -> Vec<u64>;
    /// Each bot's [`BotHelp`] so far, in slot order; bots that never
    /// helped their house are left out.
    fn bot_help(&self) -> Vec<(ModuleSource, BotHelp)>;
    fn snapshot_slots(&self) -> Result<Vec<SavedSlot>, String>;
    /// Runtime-only diagnostics; not a deterministic guest read or saved state.
    fn record_order_receipt(&mut self, _receipt: OrderReceipt) {}
    fn slot_checksum_digests(&self) -> Vec<u32>;
    fn hash_slots(&self, hasher: &mut dyn Hasher);
    fn hash_bot_orders(&self, hasher: &mut dyn Hasher);
    /// Every waiting order, in the order [`Self::hash_bot_orders`] reads them.
    fn waiting_orders(&self) -> Vec<order_types::PendingOrder>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Owner slot on [`ExtModules`] holding the live Wasm runtime backend.
#[derive(Default)]
pub struct ExtRuntimeSlot {
    /// Whether the backend holds any module: [`Self::refresh_active`]
    /// caches it for the `#[inline]` empty-module guards on hot paths.
    active: bool,
    backend: Option<Box<dyn ExtRuntimeBackend>>,
}

impl ExtRuntimeSlot {
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Re-reads whether the backend holds any module, after its slots
    /// changed.
    pub fn refresh_active(&mut self) {
        self.active = self
            .backend
            .as_deref()
            .is_some_and(|backend| !backend.is_empty());
    }

    pub(crate) fn get(&self) -> Option<&dyn ExtRuntimeBackend> {
        self.backend.as_deref()
    }

    /// The backend's own store, plugged in by `init` if another or none is:
    /// only the crate that defines `T` can name it, so this hands
    /// `vera20k-sim-ext` back the runtime it plugged in and nothing else.
    pub fn get_or_insert_with<T: ExtRuntimeBackend + 'static>(
        &mut self,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        let needs_init = !self
            .backend
            .as_deref()
            .is_some_and(|b| b.as_any().is::<T>());
        if needs_init {
            self.backend = Some(Box::new(init()));
        }
        self.backend
            .as_deref_mut()
            .and_then(|b| b.as_any_mut().downcast_mut::<T>())
            .expect("just initialized ExtRuntimeSlot")
    }

    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.backend
            .as_deref()
            .and_then(|b| b.as_any().downcast_ref::<T>())
    }
}

/// Runtime-local correlation for an accepted synchronous bot order. Native
/// observers must scope the key to their current match/runtime. No guest
/// can supply source or house; neither this key nor the journal is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderTicket {
    pub source: ModuleSource,
    pub house: usize,
    pub frame: u32,
    pub ordinal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchState { NotDispatched, ReceiverResults, Cancelled }

/// Counts are actual native command outcomes, not production/combat effects.
/// Requested is the accepted actor count (or one for a house-wide request).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderReceipt {
    pub ticket: OrderTicket,
    pub dispatch_frame: u32,
    pub requested: usize,
    pub applied: usize,
    pub refused: usize,
    pub state: DispatchState,
}
impl OrderReceipt {
    /// Deterministic guest notification payload. The caller must authenticate
    /// the current standard seat and emit only inside the canonical drain.
    /// value: submit_frame:u32 | ordinal:u32, high word first;
    /// value2: requested:u16 | applied:u16 | refused:u16, low word first.
    /// id: 0 not dispatched, 1 receiver results, 2 cancelled.
    /// EventRecord.frame is the dispatch frame (not the delivery frame).
    /// Counts beyond the wire bound are unavailable, never truncated.
    pub(crate) fn dispatch_event(self, product: Option<u64>) -> Option<ModuleEvent> {
        let house = u32::try_from(self.ticket.house).ok()?;
        let key = (u64::from(self.ticket.frame) << 32) | u64::from(self.ticket.ordinal);
        let requested = u64::from(u16::try_from(self.requested).ok()?);
        let applied = u64::from(u16::try_from(self.applied).ok()?);
        let refused = u64::from(u16::try_from(self.refused).ok()?);
        Some(ModuleEvent {
            house: Some(house),
            other: if self.state == DispatchState::ReceiverResults
                && self.requested == 1 && self.applied == 1 && self.refused == 0
            { product.filter(|&id| i64::try_from(id).is_ok()).unwrap_or(0) } else { 0 },
            value: key as i64,
            value2: (requested | (applied << 16) | (refused << 32)) as i64,
            id: match self.state {
                DispatchState::NotDispatched => 0,
                DispatchState::ReceiverResults => 1,
                DispatchState::Cancelled => 2,
            },
            ..ModuleEvent::new(vera20k_wasm_ext_abi::triggers::EVENT_ORDER_DISPATCHED, 0)
        })
    }
    pub fn note(&mut self, applied: usize, refused: usize) {
        self.applied = self.applied.saturating_add(applied);
        self.refused = self.refused.saturating_add(refused);
        if applied != 0 || refused != 0 { self.state = DispatchState::ReceiverResults; }
    }
}

/// One group drained from a module's order queue. Refused groups describe
/// commands that were accepted earlier but failed admission before execution.
/// They are receipt inputs only and must never reach the command receiver.
/// This is transient dispatch data, not part of a saved slot or guest ABI.
pub enum DueModuleOrder {
    /// Transient receipt delimiters; never part of the saved PendingOrder.
    ReceiptBegin(OrderReceipt),
    ReceiptEnd,
    Ready(Vec<CommandEnvelope>),
    Refused(Vec<CommandEnvelope>, CommandRefusal),
    /// Context query is re-run in the authoritative world immediately
    /// before the ordinary command receiver. No new native command kind.
    ContextEntry { actor: u64, target: u64, command: CommandEnvelope },
}

/// [`ExtDriverVTable::take_due_orders`]: takes due orders as ready command
/// groups or pre-dispatch refusals in deterministic order.
pub type TakeDueOrdersFn = fn(
    &EntityStore,
    &StringInterner,
    &ScenarioSession,
    &mut Houses,
    &mut ExtModules,
    u32,
    u64,
    &RuleSet,
) -> Vec<DueModuleOrder>;

/// [`ExtDriverVTable::receive_message`]: hands a `Command::ModuleMessage`
/// from a house's player to the module of the given source.
pub type ReceiveMessageFn = fn(
    &ScenarioSession,
    &Houses,
    &mut ExtModules,
    InternedId,
    u8,
    &[u8],
) -> Result<(), CommandRefusal>;

/// Function table installed on [`Simulation`] by `vera20k-sim-ext`.
pub struct ExtDriverVTable {
    pub run_phase:
        fn(&mut Simulation, &RuleSet, Option<&OverlayTypeRegistry>, &mut FrameEffects<'_>),
    pub decide: fn(&mut Simulation, &RuleSet, DecideAsk<'_>) -> Decided,
    pub raise_event: fn(&mut Simulation, &RuleSet, &mut FrameEffects<'_>, ModuleEvent),
    pub apply_offer: fn(&mut Simulation, &RuleSet, &mut FrameEffects<'_>, u64, u64, ModuleOffer),
    pub take_due_orders: TakeDueOrdersFn,
    pub raise_command_outcome: fn(
        &mut Simulation,
        &RuleSet,
        &mut FrameEffects<'_>,
        CommandSender,
        &CommandEnvelope,
        Result<(), CommandRefusal>,
    ),
    pub receive_message: ReceiveMessageFn,
    pub restore: fn(
        &ScenarioSession,
        &mut EntityStore,
        &mut Houses,
        &mut TriggerRuntime,
        &mut ExtModules,
    ) -> Result<(), String>,
}

/// Owner slot on [`Simulation`] holding the attached `vera20k-sim-ext` driver.
/// Never serialized or hashed; `Clone` preserves the attached driver table.
#[derive(Clone, Copy, Default)]
pub(crate) struct ExtDriverSlot {
    vtable: Option<&'static ExtDriverVTable>,
}

impl ExtDriverSlot {
    pub(crate) fn attach(&mut self, vtable: &'static ExtDriverVTable) {
        self.vtable = Some(vtable);
    }

    #[inline]
    pub(crate) fn vtable(&self) -> Option<&'static ExtDriverVTable> {
        self.vtable
    }
}

/// The loaded simulation modules, in run order, and the modifiers and
/// variables they own: the module state the simulation saves, hashes and
/// reads in its own systems. `vera20k-sim-ext` runs the modules and keeps
/// its own per-frame bookkeeping in the runtime it plugs into
/// [`Self::runtime_mut`]; it reaches this state only through the
/// operations below and the owner stores they hand out.
#[derive(Default)]
pub struct ExtModules {
    recorded: recorded::RecordedBots,
    // Scoped to checkpoint encoding. Ordinary player saves retain their modules.
    checkpoint_encoding: bool,
    /// The live modules (`vera20k-sim-ext`'s runtime behind
    /// [`ExtRuntimeBackend`]); empty until a module is installed.
    runtime: ExtRuntimeSlot,
    modifiers: ModifierStore,
    vars: VarStore,
    /// Timed conversions and forbidden types actions left ([`held`]).
    held: held::ActionHeld,
    /// Modules read from a save, instantiated by `restore_ext_modules`
    /// (`vera20k-sim-ext`). Deserializing never compiles a module, so
    /// describing the save layout stays data-only.
    pending: Vec<SavedSlot>,
    /// The latest [`LOG_KEPT`] log lines from modules (and why a module
    /// stopped), oldest first; `take_log` drains them.
    log: Vec<String>,
    /// The merged rules text `rules_get` reads during the match; `None`
    /// without modules.
    rules_ini: Option<IniFile>,
    /// Registered INI names and the string table ([`ini_names`]).
    ini: ini_names::IniNames,
    /// House domain claims (RFC 6i, [`claims`]).
    claims: claims::DomainClaims,
    /// Per-projectile module data and `Launch` paths ([`projectiles`]).
    projectiles: projectiles::ModuleProjectiles,
    /// The `Push`es in progress ([`motion`]).
    motions: motion::ModuleMotions,
    /// The mod's `[VeraWasm] Controller=`, for "mod AI" seats
    /// ([`seat_mod_ai_houses`]). Not saved: seats are given when the
    /// match starts, and a save carries the claims.
    controller: bool,
    /// The `Commanded` serials of the current frame (`orders`); not
    /// saved, as a save resumes at a frame boundary.
    command_serial: order_types::CommandSerial,
    /// The next trigger or modifier handle
    /// ([`Simulation::allocate_module_handle`]). Not saved: a loaded match
    /// starts past the live handles of its frame instead.
    next_module_handle: u64,
    /// Client messages waiting for `on_message` and the rate counts
    /// ([`messages`]).
    messages: messages::ClientMessages,
    /// What client modules receive ([`client_outbox`]); not saved, not
    /// hashed.
    client_outbox: ClientOutbox,
    /// The room switch "Allow automation", the global `AutomationAllowed`
    /// (appendix 7.8, RFC 6i): from the room's settings
    /// (`PersonalRules::automation_allowed`), saved with the match.
    automation_allowed: bool,
    /// A module wrote a live production rule this module phase
    /// (`Simulation::write_live_rule`): the phase's end gives every house's
    /// builds the new rate once. Never saved: a save falls between phases.
    live_rates_pending: bool,
    /// Transient spatial-grid and per-frame visibility scratch buffers for
    /// `Simulation::step_ext_module_routines`. Never saved or hashed.
    routine_scratch: routines::RoutineScratch,
}

/// What a save holds: the modules, the modifiers and the variable values
/// (the declarations come back from the module bytes).
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedExtModules<Slots = Vec<SavedSlot>> {
    slots: Slots,
    modifiers: ModifierStore,
    vars: VarValues,
    #[serde(default)]
    rules_ini: Option<IniFile>,
    #[serde(default)]
    held: held::ActionHeld,
    #[serde(default)]
    ini: ini_names::IniNames,
    #[serde(default)]
    claims: claims::DomainClaims,
    #[serde(default)]
    projectiles: projectiles::ModuleProjectiles,
    #[serde(default)]
    motions: motion::ModuleMotions,
    messages: messages::ClientMessages,
    #[serde(default)]
    automation_allowed: bool,
}

impl serde::Serialize for ExtModules {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut slots = self
            .snapshot_slots()
            .map_err(<S::Error as serde::ser::Error>::custom)?;
        if self.checkpoint_encoding {
            for slot in &mut slots {
                slot.bytes = crate::util::sha256::sha256_bytes(&slot.bytes).to_vec();
            }
        }
        // The load-time ID validator walks the serialized fields before the
        // runtime is installed. Borrow the decoded slots, including their
        // pending orders, instead of discarding them or starting guest code.
        let slots = if self.pending.is_empty() {
            slots.as_slice()
        } else {
            if self.runtime.is_active() || self.checkpoint_encoding {
                return Err(serde::ser::Error::custom("unrestored extension slots"));
            }
            self.pending.as_slice()
        };
        SavedExtModules {
            slots,
            modifiers: self.modifiers.clone(),
            vars: self.vars.values().clone(),
            rules_ini: if self.checkpoint_encoding {
                None
            } else {
                self.rules_ini.clone()
            },
            held: self.held.clone(),
            ini: self.ini.clone(),
            claims: self.claims.clone(),
            projectiles: self.projectiles.clone(),
            motions: self.motions.clone(),
            messages: self.messages.clone(),
            automation_allowed: self.automation_allowed,
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for ExtModules {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let saved: SavedExtModules = SavedExtModules::deserialize(deserializer)?;
        Ok(Self {
            pending: saved.slots,
            modifiers: saved.modifiers,
            rules_ini: saved.rules_ini,
            held: saved.held,
            ini: saved.ini,
            claims: saved.claims,
            projectiles: saved.projectiles,
            motions: saved.motions,
            messages: saved.messages,
            automation_allowed: saved.automation_allowed,
            vars: VarStore::with_values(saved.vars),
            ..Self::default()
        })
    }
}

/// The presentation copy excludes module state (RFC 15.1, item 8).
/// A copy holds no module, only the variable declarations: the world copy
/// drawing reads while the simulation ticks elsewhere
/// (`Simulation::presentation_copy`) names variables for the status
/// templates and client reads. The values stay the simulation's.
impl Clone for ExtModules {
    fn clone(&self) -> Self {
        Self {
            vars: self.vars.declarations_only(),
            ..Self::default()
        }
    }
}

impl ExtModules {
    fn snapshot_slots(&self) -> Result<Vec<SavedSlot>, String> {
        self.runtime
            .get()
            .map_or_else(|| Ok(Vec::new()), ExtRuntimeBackend::snapshot_slots)
    }

    /// What the bots did, while a recording captures or plays it.
    #[inline]
    pub fn recorded_bots(&self) -> &recorded::RecordedBots {
        &self.recorded
    }

    #[inline]
    pub fn recorded_bots_mut(&mut self) -> &mut recorded::RecordedBots {
        &mut self.recorded
    }

    /// Until [`Self::end_checkpoint_encoding`], serializing writes module
    /// digests in place of module code and leaves out the merged rules, both
    /// of which the restoring launch supplies.
    pub(crate) fn begin_checkpoint_encoding(&mut self) {
        self.checkpoint_encoding = true;
    }

    /// Back to the encoding player saves use.
    pub(crate) fn end_checkpoint_encoding(&mut self) {
        self.checkpoint_encoding = false;
    }

    /// Only the trusted local launch supplies executable code. Check every
    /// slot before the driver can instantiate any of them.
    pub(crate) fn bind_checkpoint_modules(&mut self, fresh: &Self) -> anyhow::Result<()> {
        let trusted = fresh.snapshot_slots().map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            self.pending.len() == trusted.len()
                && self.rules_ini.is_none()
                && self.claims.matches_checkpoint_roster(&fresh.claims)
                && self.automation_allowed == fresh.automation_allowed,
            "checkpoint module seats differ"
        );
        for (slot, local) in self.pending.iter_mut().zip(trusted) {
            anyhow::ensure!(
                slot.source == local.source
                    && slot.name == local.name
                    && slot.memory_seats == local.memory_seats
                    && slot.frame_budget == local.frame_budget
                    && slot.seat_budget == local.seat_budget
                    && (slot.disabled.is_none() || self.claims.seats(slot.source) == 0)
                    && slot.rng.valid_checkpoint()
                    && slot.bytes == crate::util::sha256::sha256_bytes(&local.bytes),
                "checkpoint module identity or budget differs"
            );
            slot.bytes = local.bytes;
        }
        self.controller = fresh.controller;
        self.rules_ini = fresh.rules_ini.clone();
        Ok(())
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.runtime.is_active() && !self.recorded.playing()
    }

    /// A decoded world cannot be saved as a live match before restore.
    pub fn has_pending_slots(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The live runtime `vera20k-sim-ext` plugs in.
    #[inline]
    pub fn runtime(&self) -> &ExtRuntimeSlot {
        &self.runtime
    }

    #[inline]
    pub fn runtime_mut(&mut self) -> &mut ExtRuntimeSlot {
        &mut self.runtime
    }

    pub(crate) fn record_order_receipt(&mut self, receipt: OrderReceipt) {
        if let Some(backend) = self.runtime.backend.as_deref_mut() {
            backend.record_order_receipt(receipt);
        }
    }

    pub(crate) fn modifiers_mut(&mut self) -> &mut ModifierStore {
        &mut self.modifiers
    }

    /// After a load: every object's and house's modifier cache rebuilt from
    /// the saved modifiers. The body rates it writes are the saved ones.
    pub fn refresh_modifier_caches(&mut self, entities: &mut EntityStore, houses: &mut Houses) {
        self.modifiers.refresh_all(entities, houses);
    }

    /// What a stopped module leaves (RFC section 3; its completed effects
    /// stay): its house domain claims go back to the native AI (RFC 6i),
    /// a seat's bot's too, so the native AI plays on its house (RFC 6j);
    /// its waiting client messages and its triggers go; `reason` is kept in
    /// the log and shown to the players (`ExtModuleStopped`).
    pub fn retire_source(
        &mut self,
        triggers: &mut TriggerRuntime,
        trigger_effects: &mut crate::sim::world::FrameChannel<
            crate::sim::trigger_runtime::TriggerEffect,
        >,
        source: ModuleSource,
        reason: String,
    ) {
        self.claims.release(source);
        self.messages.clear(source);
        self.held.remove_routines_of(source);
        self.keep_log(reason.clone());
        triggers.module_triggers_mut().remove_source(source);
        trigger_effects
            .emit_all([crate::sim::trigger_runtime::TriggerEffect::ExtModuleStopped { reason }]);
    }

    /// Takes the loaded modules' variable declarations, in load order (the
    /// mod module's first): their install step. Values stay.
    pub fn declare_vars<'a>(
        &mut self,
        modules: impl Iterator<Item = (ModuleSource, &'a [vera20k_wasm_ext_abi::VarDecl])>,
    ) {
        self.vars.declare(modules);
    }

    /// What actions left held across frames ([`held`]).
    pub fn held(&self) -> &held::ActionHeld {
        &self.held
    }

    pub(crate) fn held_mut(&mut self) -> &mut held::ActionHeld {
        &mut self.held
    }

    /// Attaches an engine-side micro routine (`AttachRoutine`, 1043).
    pub fn attach_routine(&mut self, object: u64, routine: routines::HeldRoutine) -> bool {
        self.held.attach_routine(object, routine)
    }

    /// Detaches an engine-side micro routine (`DetachRoutine`, 1044).
    pub fn detach_routine(
        &mut self,
        object: u64,
        kind: Option<routines::RoutineKind>,
        origin: ModuleSource,
    ) -> bool {
        self.held.detach_routine(object, kind, origin)
    }

    pub(crate) fn take_routine_scratch(&mut self) -> routines::RoutineScratch {
        std::mem::take(&mut self.routine_scratch)
    }

    pub(crate) fn restore_routine_scratch(&mut self, scratch: routines::RoutineScratch) {
        self.routine_scratch = scratch;
    }

    /// Registered INI names and the string table ([`ini_names`]).
    pub fn ini(&self) -> &ini_names::IniNames {
        &self.ini
    }

    pub fn ini_mut(&mut self) -> &mut ini_names::IniNames {
        &mut self.ini
    }

    /// House domain claims ([`claims`]).
    pub fn claims(&self) -> &claims::DomainClaims {
        &self.claims
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn claims_mut_for_test(&mut self) -> &mut claims::DomainClaims {
        &mut self.claims
    }

    /// Per-projectile module data and paths ([`projectiles`]).
    pub fn projectiles(&self) -> &projectiles::ModuleProjectiles {
        &self.projectiles
    }

    /// A live production rule was written (`Simulation::write_live_rule`):
    /// the module phase's end refreshes every house's build rates.
    pub(crate) fn note_live_rule_write(&mut self) {
        self.live_rates_pending = true;
    }

    /// The `Push`es in progress ([`motion`]).
    pub(crate) fn motions_mut(&mut self) -> &mut motion::ModuleMotions {
        &mut self.motions
    }

    /// Client messages waiting for `on_message` ([`messages`]).
    pub fn messages(&self) -> &messages::ClientMessages {
        &self.messages
    }

    pub fn messages_mut(&mut self) -> &mut messages::ClientMessages {
        &mut self.messages
    }

    /// Queues a notification for client modules ([`client_outbox`]).
    pub fn push_client_notify(&mut self, notify: ClientNotify) {
        self.client_outbox.push_notify(notify);
    }

    /// Queues a forwarded simulation event for client modules.
    pub fn push_client_sim_event(&mut self, event: ClientSimEvent) {
        self.client_outbox.push_sim_event(event);
    }

    /// The `Commanded` serial of a module order's command at `frame`
    /// (`orders`).
    pub fn command_serial(
        &mut self,
        frame: u32,
        key: (InternedId, i32, u64, Option<(u16, u16)>),
    ) -> i64 {
        self.command_serial.serial(frame, key)
    }

    /// The match's module policy, taken when its modules are installed:
    /// the mod's `[VeraWasm] Controller=` and the room's "Allow
    /// automation" switch.
    pub fn adopt_policy(&mut self, controller: bool, automation_allowed: bool) {
        self.controller = controller;
        self.automation_allowed = automation_allowed;
    }

    /// The names the rules stage's `vera_init` calls registered, taken when
    /// the modules are installed.
    pub fn adopt_ini_names(&mut self, ini: ini_names::IniNames) {
        self.ini = ini;
    }

    /// Keeps the merged rules text `rules_get` reads during the match.
    pub fn keep_rules_ini(&mut self, rules_ini: IniFile) {
        self.rules_ini = Some(rules_ini);
    }

    /// The merged rules text kept for `rules_get`, when simulation modules are
    /// installed.
    pub fn rules_ini(&self) -> Option<&IniFile> {
        self.rules_ini.as_ref()
    }

    /// Lends the merged rules text out for one module call, which cannot
    /// read it through `self` while it holds the world;
    /// [`Self::return_rules_ini`] puts it back.
    pub fn lend_rules_ini(&mut self) -> Option<IniFile> {
        self.rules_ini.take()
    }

    pub fn return_rules_ini(&mut self, rules_ini: Option<IniFile>) {
        self.rules_ini = rules_ini;
    }

    /// The modules a save carried, for `restore_ext_modules` to instantiate.
    pub fn take_pending_slots(&mut self) -> Vec<SavedSlot> {
        std::mem::take(&mut self.pending)
    }

    /// The next command starts a new `Commanded` serial: one module order's
    /// commands share one (`orders`).
    #[inline]
    pub(crate) fn begin_command_group(&mut self) {
        self.command_serial.begin_group();
    }

    /// Each loaded module's source and, once it stopped, why.
    pub fn status(&self) -> Vec<(ModuleSource, Option<String>)> {
        self.runtime
            .get()
            .map_or_else(Vec::new, ExtRuntimeBackend::status)
    }

    /// Operations used by each module's latest `on_frame`.
    pub fn last_frame_ops(&self) -> Vec<u64> {
        self.runtime
            .get()
            .map_or_else(Vec::new, ExtRuntimeBackend::last_frame_ops)
    }

    /// Each bot's [`BotHelp`] so far, in slot order; bots that never
    /// helped their house are left out.
    pub fn bot_help(&self) -> Vec<(ModuleSource, BotHelp)> {
        self.runtime
            .get()
            .map_or_else(Vec::new, ExtRuntimeBackend::bot_help)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rules_ini_for_test(&mut self, rules_ini: Option<IniFile>) {
        self.rules_ini = rules_ini;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_controller_for_test(&mut self, controller: bool) {
        self.controller = controller;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_automation_allowed_for_test(&mut self, allowed: bool) {
        self.automation_allowed = allowed;
    }

    /// Keeps `line`, dropping the oldest past [`LOG_KEPT`].
    pub fn keep_log(&mut self, line: String) {
        if self.log.len() >= LOG_KEPT {
            self.log.remove(0);
        }
        self.log.push(line);
    }

    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// The modifiers modules hold.
    pub fn modifiers(&self) -> &ModifierStore {
        &self.modifiers
    }

    /// The declared variables (RFC 6e), for client reads.
    pub fn vars(&self) -> &VarStore {
        &self.vars
    }

    /// A declared variable's value for `holder` (`0` global, else a house
    /// or object reference); `None` for an unknown variable, a wrong scope
    /// or a gone holder.
    pub fn declared_var(
        &self,
        entities: &EntityStore,
        houses: &Houses,
        scope: i64,
        var: i32,
    ) -> Option<i64> {
        let holder = self
            .vars
            .holder(
                scope,
                var,
                |index| index < houses.order().len(),
                |id| entities.get(id).is_some(),
            )
            .ok()??;
        Some(self.vars.get(var, holder))
    }

    /// One 32-bit FNV-1a digest per module over its globals and its memory
    /// page digests ([`PageDigests`], the 1/15 rotation), for the
    /// multiplayer frame checksum, then one over the modifiers and the
    /// declared variables' values when any are held. Byte-wise, in handle and
    /// key order, so 32- and 64-bit platforms agree.
    pub fn checksum_digests(&self) -> impl Iterator<Item = u32> + '_ {
        let modules = self
            .runtime
            .get()
            .map_or_else(Vec::new, ExtRuntimeBackend::slot_checksum_digests)
            .into_iter();
        let values = self.vars.values();
        let held = !self.modifiers.is_empty()
            || !values.global.is_empty()
            || !values.house.is_empty()
            || !values.object.is_empty();
        let ini = (!self.ini.is_empty()).then(|| fnv1a(self.ini.state_bytes()));
        let claims = (!self.claims.is_empty()).then(|| fnv1a(self.claims.state_bytes()));
        let projectiles =
            (!self.projectiles.is_empty()).then(|| fnv1a(self.projectiles.state_bytes()));
        let motions = (!self.motions.is_empty()).then(|| fnv1a(self.motions.state_bytes()));
        let messages = (!self.messages.is_empty()).then(|| fnv1a(self.messages.state_bytes()));
        // The house production controls (0.3.0), which CanBuild and the
        // Factory sweep read, and attached micro routines (0.6.5).
        let controls = self.held.house_controls_bytes().map(fnv1a);
        let routines = self.held.routines_bytes().map(|bytes| fnv1a(bytes.into_iter()));
        modules
            .chain(held.then(|| fnv1a(self.held_state_bytes())))
            .chain(controls)
            .chain(routines)
            .chain(ini)
            .chain(claims)
            .chain(projectiles)
            .chain(motions)
            .chain(messages)
    }

    /// The modifiers and declared-variable values as checksum bytes.
    fn held_state_bytes(&self) -> impl Iterator<Item = u8> + '_ {
        let modifiers = self.modifiers.iter().flat_map(|(handle, m)| {
            let expires = m.expires.map_or(-1, i64::from);
            [handle, m.target]
                .into_iter()
                .flat_map(u64::to_le_bytes)
                .chain([m.stat as u8, m.op as u8, m.origin.tag() as u8])
                .chain(
                    [m.value, expires, m.source]
                        .into_iter()
                        .flat_map(i64::to_le_bytes),
                )
                .chain(m.group.to_le_bytes())
        });
        let values = self.vars.values();
        let global = values
            .global
            .iter()
            .flat_map(|(var, value)| var.to_le_bytes().into_iter().chain(value.to_le_bytes()));
        let house = values.house.iter().flat_map(|((var, house), value)| {
            var.to_le_bytes()
                .into_iter()
                .chain(house.to_le_bytes())
                .chain(value.to_le_bytes())
        });
        let object = values.object.iter().flat_map(|((id, var), value)| {
            id.to_le_bytes()
                .into_iter()
                .chain(var.to_le_bytes())
                .chain(value.to_le_bytes())
        });
        // Section tags keep an entry from reading as one of another kind.
        modifiers
            .chain([1])
            .chain(global)
            .chain([2])
            .chain(house)
            .chain([3])
            .chain(object)
    }

    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        b"ext-modules-v1".hash(hasher);
        if let Some(backend) = self.runtime.get() {
            backend.hash_slots(hasher);
        }
        self.modifiers.hash(hasher);
        self.vars.values().hash(hasher);
        if !self.held.is_empty() {
            self.held.hash(hasher);
        }
        if !self.ini.is_empty() {
            for byte in self.ini.state_bytes() {
                byte.hash(hasher);
            }
        }
        if !self.claims.is_empty() {
            self.claims.hash(hasher);
        }
        if !self.projectiles.is_empty() {
            self.projectiles.hash(hasher);
        }
        if !self.motions.is_empty() {
            self.motions.hash(hasher);
        }
        if !self.messages.is_empty() {
            self.messages.hash(hasher);
        }
        if self.automation_allowed {
            b"automation-allowed".hash(hasher);
        }
    }

    /// The global `AutomationAllowed` (appendix 7.8): whether the room
    /// allows client modules to play for their player (RFC 6i,
    /// `client_send_order`).
    pub fn automation_allowed(&self) -> bool {
        self.automation_allowed
    }
}

/// Drops what modules hold on an object that leaves the game: its
/// modifiers and object-scope variables.
#[inline]
pub(crate) fn forget_ext_module_object(ext_modules: &mut ExtModules, stable_id: u64) {
    if !ext_modules.modifiers.is_empty() {
        ext_modules.modifiers.forget_object(stable_id);
    }
    ext_modules.vars.forget_object(stable_id);
    ext_modules.held.forget_object(stable_id);
    ext_modules.projectiles.forget(stable_id);
    ext_modules.motions.end_push(stable_id);
}

fn allocate_module_handle(
    session: &ScenarioSession,
    triggers: &TriggerRuntime,
    modules: &mut ExtModules,
) -> Option<u64> {
    let frame = u64::from(session.binary_frame());
    if frame >> (45 - MODULE_HANDLE_FRAME_SHIFT) != 0 {
        return None;
    }
    let first = MODULE_HANDLE_BIT | frame << MODULE_HANDLE_FRAME_SHIFT;
    let frame_handles = first..=first | ((1 << MODULE_HANDLE_FRAME_SHIFT) - 1);
    let live = triggers
        .module_triggers()
        .last_handle_in(frame_handles.clone())
        .max(modules.modifiers.last_handle_in(frame_handles.clone()));
    let handle = modules
        .next_module_handle
        .max(live.map_or(first, |last| last + 1))
        .max(first);
    if !frame_handles.contains(&handle) {
        return None;
    }
    modules.next_module_handle = handle + 1;
    Some(handle)
}

impl Simulation {
    /// A new trigger or modifier handle ([`MODULE_HANDLE_BIT`]): this
    /// frame's next one, and past every live handle of the frame, as the
    /// count is not saved. A match loaded from a save made before its first
    /// module phase runs that phase in frame 0, where the mod's INI
    /// triggers were made; a save also falls after the frame's pending
    /// deletes, which run in the next frame's number and can fire `Modify`
    /// actions. Residual: a handle drawn in the save's frame and already
    /// gone (a refused modifier, a removed one) can be drawn again after
    /// the load, where the match played on would draw the next. Every peer
    /// that loads the save draws alike. Draws no object serial. `None` once
    /// this frame has made 65,536 handles, or from frame 2^29 on.
    pub fn allocate_module_handle(&mut self) -> Option<u64> {
        allocate_module_handle(&self.session, &self.trigger_runtime, &mut self.ext_modules)
    }

    /// Shows `text`, a Wasm module's log line or load notice, to the
    /// players (`ExtModuleNotice`).
    pub fn post_module_notice(&mut self, text: String) {
        self.publish_trigger_effects([
            crate::sim::trigger_runtime::TriggerEffect::ExtModuleNotice { text },
        ]);
    }

    /// Attach the `vera20k-sim-ext` Wasm extension runtime driver.
    pub(crate) fn attach_ext_driver(&mut self, vtable: &'static ExtDriverVTable) {
        self.ext_driver.attach(vtable);
    }

    #[inline]
    pub fn ext_modules(&self) -> &ExtModules {
        &self.ext_modules
    }

    #[inline]
    pub fn ext_modules_mut(&mut self) -> &mut ExtModules {
        &mut self.ext_modules
    }

    /// [`ExtModules::retire_source`]: what a stopped module leaves.
    pub fn retire_ext_module_source(&mut self, source: ModuleSource, reason: String) {
        self.ext_modules.retire_source(
            &mut self.trigger_runtime,
            &mut self.trigger_effects,
            source,
            reason,
        );
    }

    /// The module trigger registry, which the module host creates, queues
    /// and fires triggers in.
    pub fn module_triggers_mut(&mut self) -> &mut crate::sim::trigger_runtime::ModuleTriggers {
        self.trigger_runtime.module_triggers_mut()
    }

    /// Whether events of the forwarded kinds go to the client outbox: on
    /// while client modules run.
    pub fn set_module_event_forwarding(&mut self, on: bool) {
        self.trigger_runtime.set_client_forwarding(on);
    }

    /// Run the Wasm extension module phase when modules are installed. The
    /// live production rules the modules wrote in it give every house's
    /// builds their new rate once at its end, however many writes there were.
    #[inline]
    pub(crate) fn run_ext_module_phase(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(vtable) = self.ext_driver.vtable() {
            (vtable.run_phase)(self, rules, overlay_registry, frame_effects);
        }
        if std::mem::take(&mut self.ext_modules.live_rates_pending) {
            self.refresh_house_build_rates(rules);
        }
    }

    /// Answer a decision ask through the attached extension module driver.
    #[inline]
    pub fn decide(&mut self, rules: &RuleSet, ask: DecideAsk<'_>) -> Decided {
        if !self.trigger_runtime.module_decides(ask.0.event.kind) {
            return Decided::default();
        }
        match self.ext_driver.vtable() {
            Some(vtable) => (vtable.decide)(self, rules, ask),
            None => Decided::default(),
        }
    }

    /// A module's write to a bullet's `Target`
    /// ([`module_projectile::retarget`]).
    ///
    /// [`module_projectile::retarget`]: crate::sim::combat::module_projectile::retarget
    pub fn retarget_module_projectile(&mut self, id: u64, reference: i64) -> bool {
        crate::sim::combat::module_projectile::retarget(
            &mut self.projectiles,
            &self.substrate.logic,
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            id,
            reference,
        )
    }

    /// Raise an object event for bound module triggers and client forwarding.
    #[inline]
    pub fn raise_module_event(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        event: ModuleEvent,
    ) {
        if !self.trigger_runtime.module_listens(event.kind) {
            return;
        }
        if let Some(vtable) = self.ext_driver.vtable() {
            (vtable.raise_event)(self, rules, frame_effects, event);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn errand_effect_observable_for_test(&self, rules: &RuleSet, actor: u64, target: u64) -> bool {
        ErrandEffectMeta::capture(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            &self.house_alliances,
            &self.fog,
            self.map.resolved_terrain.as_ref(),
            rules,
            actor,
            target,
        )
        .is_some()
    }

    /// Raise one own-seat F3 errand positive effect event from captured real
    /// effect metadata. Payload: house actor-owner index, subject actor raw,
    /// other target raw, id actor TechnoType low ID, cell target cell, value=0,
    /// value2=0; frame is stamped when the EventRecord is built.
    pub(crate) fn raise_errand_effect_event(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        kind: i32,
        actor: u64,
        target: u64,
        meta: ErrandEffectMeta,
    ) {
        self.raise_module_event(
            rules,
            frame_effects,
            ModuleEvent {
                house: Some(meta.house_index),
                other: target,
                cell: Some(meta.cell),
                id: meta.type_id,
                value: 0,
                value2: 0,
                ..ModuleEvent::new(kind, actor)
            },
        );
    }

    /// Raise `RepairToggled` for a recorded exact 0<->1 repair-byte
    /// transition using the owner and type captured at the switch. Payload
    /// matches the original command emit: `house=owner index`, `subject=id`,
    /// `other=0`, `id=TechnoType low ID`, `value=on`, `value2=previous`.
    fn raise_repair_toggled_transition(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        building: u64,
        owner: crate::sim::intern::InternedId,
        type_ref: crate::sim::intern::InternedId,
        on: bool,
        previous: bool,
        source: i64,
    ) {
        if on == previous {
            return;
        }
        let Some(name) = self.interner.try_resolve(type_ref) else {
            return;
        };
        let Some(handle) = rules.type_handle(name) else {
            return;
        };
        let Ok(type_id) = i32::try_from(handle.0) else {
            return;
        };
        let Some(house) = self
            .houses
            .index_of(owner)
            .and_then(|index| u32::try_from(index).ok())
        else {
            return;
        };
        self.raise_module_event(
            rules,
            frame_effects,
            ModuleEvent {
                house: Some(house),
                value: on as i64,
                value2: previous as i64,
                other: source.max(0) as u64,
                id: type_id,
                ..ModuleEvent::new(
                    vera20k_wasm_ext_abi::triggers::EVENT_REPAIR_TOGGLED,
                    building,
                )
            },
        );
    }

    /// Raise `RepairToggled` if `id` is now in a different repair state than
    /// `previous`. Used by direct writes outside the production queue (e.g.
    /// `ChangeOwner` capture stop). Never emits for an unchanged byte.
    pub(crate) fn raise_repair_toggled(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        id: u64,
        previous: bool,
        source: i64,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let on = entity.building.repairing.is_on();
        if on == previous {
            return;
        }
        let owner = entity.owner();
        let type_ref = entity.type_ref();
        self.raise_repair_toggled_transition(
            rules,
            frame_effects,
            id,
            owner,
            type_ref,
            on,
            previous,
            source,
        );
    }

    /// Drain every exact repair-byte transition recorded by low-level repair
    /// writers and raise its `RepairToggled` module event in order. Call at
    /// the command/world boundary right after the repair-producing call.
    pub(crate) fn drain_repair_toggles(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if self.substrate.repair_toggles.is_empty() {
            return;
        }
        for toggle in self.substrate.repair_toggles.take() {
            self.raise_repair_toggled_transition(
                rules,
                frame_effects,
                toggle.building,
                toggle.owner,
                toggle.type_ref,
                toggle.on,
                !toggle.on,
                toggle.source as i64,
            );
        }
    }

    /// Offer a queued follow-up event to a module trigger.
    #[inline]
    pub(crate) fn apply_module_offer(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        offer: ModuleOffer,
    ) {
        if let Some(vtable) = self.ext_driver.vtable() {
            (vtable.apply_offer)(self, rules, frame_effects, handle, holder, offer);
        }
    }

    /// Raise `Commanded` / `OrderRefused` / `OrderSucceeded` for an executed
    /// player or module command.
    #[inline]
    pub(crate) fn raise_module_command_outcome(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        sender: CommandSender,
        command: &CommandEnvelope,
        outcome: Result<(), CommandRefusal>,
    ) {
        let listens = match outcome {
            Ok(()) => {
                self.trigger_runtime
                    .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_COMMANDED)
                    || self
                        .trigger_runtime
                        .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_ORDER_SUCCEEDED)
            }
            Err(_) => self
                .trigger_runtime
                .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_ORDER_REFUSED),
        };
        if !listens {
            return;
        }
        if let Some(vtable) = self.ext_driver.vtable() {
            (vtable.raise_command_outcome)(self, rules, frame_effects, sender, command, outcome);
        }
    }

    /// Drain due module house orders for this command step.
    #[inline]
    pub(crate) fn take_due_ext_module_orders(
        &mut self,
        binary_frame: u32,
        next_serial: u64,
        rules: &RuleSet,
    ) -> Vec<DueModuleOrder> {
        if self.ext_modules.is_empty() {
            return Vec::new();
        }
        match self.ext_driver.vtable() {
            Some(vtable) => (vtable.take_due_orders)(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.houses,
                &mut self.ext_modules,
                binary_frame,
                next_serial,
                rules,
            ),
            None => Vec::new(),
        }
    }

    /// Receive a `Command::ModuleMessage` from a client module.
    #[inline]
    pub(crate) fn receive_ext_module_message(
        &mut self,
        owner: InternedId,
        source: u8,
        data: &[u8],
    ) -> Result<(), CommandRefusal> {
        match self.ext_driver.vtable() {
            Some(vtable) => (vtable.receive_message)(
                &self.session,
                &self.houses,
                &mut self.ext_modules,
                owner,
                source,
                data,
            ),
            None => Err(CommandRefusal::Other),
        }
    }

    /// Restore extension modules after deserializing a snapshot.
    pub(crate) fn restore_ext_modules_after_load(&mut self) -> Result<(), String> {
        if !self.ext_modules.pending.is_empty() {
            let Some(vtable) = self.ext_driver.vtable() else {
                return Err(
                    "saved match contains Wasm extension modules, but vera20k-sim-ext is not attached"
                        .to_owned(),
                );
            };
            return (vtable.restore)(
                &self.session,
                &mut self.substrate.entities,
                &mut self.houses,
                &mut self.trigger_runtime,
                &mut self.ext_modules,
            );
        }
        self.ext_modules
            .modifiers
            .refresh_all(&mut self.substrate.entities, &mut self.houses);
        claims::sync_module_seats(&mut self.houses, &self.ext_modules.claims);
        Ok(())
    }
}

/// References are below 2^53.
const REF_LIMIT: i64 = 1 << 53;

/// What a nonzero reference names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref {
    Object(u64),
    House(usize),
    /// House `house`'s Super of `[SuperWeaponTypes]` entry `index`.
    SuperWeapon {
        house: usize,
        index: usize,
    },
    Type {
        kind: i32,
        id: u32,
    },
    Cell {
        x: u16,
        y: u16,
    },
    /// A waypoint number.
    Waypoint(i32),
    /// The global rules reference (kind 4, payload 0).
    Global,
}

/// Decodes a reference; `None` for 0. Client kinds (5, 6) and unknown kinds
/// are invalid in the simulation.
pub fn decode_ref(reference: i64) -> Result<Option<Ref>, vera20k_wasm_ext_abi::Invalid> {
    if reference == 0 {
        return Ok(None);
    }
    if !(0..REF_LIMIT).contains(&reference) {
        return Err(vera20k_wasm_ext_abi::Invalid(format!(
            "{reference:#x} is not a reference"
        )));
    }
    let payload = reference & ((1 << REF_KIND_SHIFT) - 1);
    Ok(Some(match reference >> REF_KIND_SHIFT {
        0 if reference & HOUSE_REF_BIT != 0 => Ref::House((payload & !HOUSE_REF_BIT) as usize),
        0 if reference & SUPER_REF_BIT != 0 => Ref::SuperWeapon {
            house: ((payload & !SUPER_REF_BIT) >> 16) as usize,
            index: (payload & 0xFFFF) as usize,
        },
        0 => Ref::Object(payload as u64),
        REF_TYPE => Ref::Type {
            kind: (payload >> 32) as i32,
            id: payload as u32,
        },
        REF_CELL if payload >> 32 == 0 => Ref::Cell {
            x: (payload >> 16) as u16,
            y: payload as u16,
        },
        REF_WAYPOINT => match i32::try_from(payload) {
            Ok(number) => Ref::Waypoint(number),
            Err(_) => {
                return Err(vera20k_wasm_ext_abi::Invalid(format!(
                    "{reference:#x} is not a waypoint"
                )));
            }
        },
        REF_GLOBAL if payload == 0 => Ref::Global,
        _ => {
            return Err(vera20k_wasm_ext_abi::Invalid(format!(
                "{reference:#x} is not a simulation reference"
            )));
        }
    }))
}

/// A waypoint's cell; `None` for a waypoint the map does not set.
pub(super) fn waypoint_cell(session: &ScenarioSession, number: i32) -> Option<(u16, u16)> {
    if !session.waypoint_is_valid(number) {
        return None;
    }
    let (x, y) = session.waypoint_cell(number)?;
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

/// A client module's cell argument (RFC 10; appendix "References"): a
/// cell, or a waypoint's cell (`NotFound` for a waypoint the map does not
/// set). Any other reference is invalid.
pub fn client_cell(
    session: &ScenarioSession,
    reference: i64,
) -> Result<Result<(u16, u16), vera20k_wasm_ext_abi::Status>, vera20k_wasm_ext_abi::Invalid> {
    match decode_ref(reference)? {
        Some(Ref::Cell { x, y }) => Ok(Ok((x, y))),
        Some(Ref::Waypoint(number)) => {
            Ok(waypoint_cell(session, number).ok_or(vera20k_wasm_ext_abi::Status::NotFound))
        }
        _ => Err(vera20k_wasm_ext_abi::Invalid(format!(
            "{reference:#x} is not a cell"
        ))),
    }
}

/// A client module's object argument: the object ID. Any other reference
/// (0 included) is invalid.
pub fn client_object(reference: i64) -> Result<u64, vera20k_wasm_ext_abi::Invalid> {
    match decode_ref(reference)? {
        Some(Ref::Object(id)) => Ok(id),
        _ => Err(vera20k_wasm_ext_abi::Invalid(format!(
            "{reference:#x} is not an object"
        ))),
    }
}

/// A cell's reference, for a client read (the camera's `Cell`).
pub const fn client_cell_ref(x: u16, y: u16) -> i64 {
    cell_ref(x, y)
}
