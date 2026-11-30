//! Radio contact RPC — the message/response opcodes, the `Contacts` slot store
//! and the synchronous transmit bus (`RadioClass::Transmit_Message @
//! 0x0065A970`). Every receiver runs inline inside the sender's transmit, so
//! nested replies finish before the outer transmit returns; the per-class
//! receive chain lives in [`receive`]. Opcodes equal the original radio
//! protocol's wire values so dispatch stays a direct discriminant match. Pure
//! enums + integer slots — no float, no RNG. Native evidence:
//! tools/spatial_oracle/refinery_dock.json (`radio` and `can_dock` rows).
//! sim/ only — never render/ui/audio/net.
use serde::{Deserialize, Serialize};

#[cfg(all(test, tests_sim_p_s))]
mod civilian_tests;
pub mod contacts;
pub mod receive;
mod tether;
pub use contacts::Contacts;
pub(crate) use receive::receive_radio;
pub use tether::Tether;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::LifecycleTestEvent;
use crate::sim::world::{FrameEffects, Simulation};

use crate::sim::entity_store::EntityStore;
#[cfg(any(test, feature = "test-support"))]
use std::cell::RefCell;

/// Ordered radio boundaries exposed only to crate tests.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadioTestEvent {
    BroadcastSlotRead {
        sender_sid: u64,
        slot: usize,
        target_sid: Option<u64>,
    },
    SenderBreakCleared {
        sender_sid: u64,
        target_sid: u64,
    },
    ReceiverClassEffect {
        receiver_sid: u64,
        sender_sid: u64,
    },
    ReceiverCommonCleared {
        receiver_sid: u64,
        sender_sid: u64,
    },
    ObjectMarkRefresh {
        receiver_sid: u64,
        sender_sid: Option<u64>,
        sender_cell_marked: Option<bool>,
        sender_cell_listed: Option<bool>,
        accepted: bool,
    },
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static RADIO_TEST_TRACE: RefCell<Vec<RadioTestEvent>> = const { RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn clear_test_trace() {
    RADIO_TEST_TRACE.with(|trace| trace.borrow_mut().clear());
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_test_trace() -> Vec<RadioTestEvent> {
    RADIO_TEST_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

#[cfg(any(test, feature = "test-support"))]
fn record_test_event(event: RadioTestEvent) {
    RADIO_TEST_TRACE.with(|trace| trace.borrow_mut().push(event));
}

/// One transmit as the native oracle records it: sender, message, receiver
/// and the reply, logged in entry order (a nested transmit follows its outer
/// one) with the reply filled in when the transmit returns.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransmitRecord {
    pub(crate) sender_sid: u64,
    pub(crate) msg: u8,
    pub(crate) target_sid: u64,
    pub(crate) reply: Option<u8>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TRANSMIT_LOG: RefCell<Vec<TransmitRecord>> = const { RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_transmit_log() -> Vec<TransmitRecord> {
    TRANSMIT_LOG.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

/// Send BREAK synchronously to every live contact before Techno Conceal.
///
/// Only the capacity is captured. Each sparse slot is re-read immediately
/// before dispatch so mutations made by an earlier receiver are visible to the
/// remaining ascending-slot walk, matching `Broadcast_Radio_ToAll @ 0x0065ACE0`.
/// No entity borrow is held across [`transmit`].
pub(crate) fn broadcast_break(
    sim: &mut Simulation,
    sender_sid: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    broadcast(sim, sender_sid, RadioMessage::Break, rules, effects);
}

/// Radio65ACE0, shared by landing24/takeoff25 and teardown3. Receivers may
/// mutate later sparse slots synchronously; never collect contacts up front.
pub(crate) fn broadcast(
    sim: &mut Simulation,
    sender_sid: u64,
    message: RadioMessage,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let capacity = sim
        .substrate
        .entities
        .get(sender_sid)
        .map_or(0, |sender| sender.seldom.radio_contacts.capacity());

    for slot in 0..capacity {
        let target_sid = sim
            .substrate
            .entities
            .get(sender_sid)
            .and_then(|sender| sender.seldom.radio_contacts.slot(slot));

        #[cfg(any(test, feature = "test-support"))]
        record_test_event(RadioTestEvent::BroadcastSlotRead {
            sender_sid,
            slot,
            target_sid,
        });
        #[cfg(any(test, feature = "test-support"))]
        if message == RadioMessage::Break {
            sim.trace_lifecycle_for_test(LifecycleTestEvent::BreakSlot {
                slot,
                target: target_sid,
            });
        }

        if let Some(target_sid) = target_sid {
            transmit(
                sim,
                sender_sid,
                target_sid,
                message,
                RadioPayload::default(),
                rules,
                effects,
            );
        }
    }
}

/// `RadioClass::Transmit_Message @ 0x0065A970` (vtable +0x27C): the sender-side
/// HELLO and OVER_OUT bookkeeping, then the receiver's class chain
/// ([`receive_radio`]). Every other opcode returns the receiver's answer
/// unchanged. The receiver only ever sees an RTTI-filtered (Techno) sender
/// (`As_Techno @ 0x0040DD70`). `rules` reaches the type-aware receivers.
/// The borrowed frame effects follow synchronous nested dispatch and are
/// never retained in contacts or the wire payload.
pub fn transmit(
    sim: &mut Simulation,
    sender_sid: u64,
    target_sid: u64,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    if msg == RadioMessage::AnimStop {
        return transmit_anim_stop(&sim.substrate, &sim.interner, sender_sid, target_sid, rules);
    }
    #[cfg(any(test, feature = "test-support"))]
    let log_index = log_transmit(sender_sid, msg, target_sid);
    let filtered = as_techno(&sim.substrate.entities, sender_sid);
    let reply = match msg {
        RadioMessage::Hello => {
            transmit_hello(sim, sender_sid, target_sid, filtered, rules, effects)
        }
        RadioMessage::Break => {
            transmit_over_out(sim, sender_sid, target_sid, filtered, rules, effects)
        }
        _ => receive_radio(sim, target_sid, filtered, msg, payload, rules, effects),
    };
    #[cfg(any(test, feature = "test-support"))]
    log_transmit_reply(log_index, reply);
    reply
}

/// Record a transmit in the test log; answers its index for the reply.
#[cfg(any(test, feature = "test-support"))]
fn log_transmit(sender_sid: u64, msg: RadioMessage, target_sid: u64) -> usize {
    TRANSMIT_LOG.with(|log| {
        let mut log = log.borrow_mut();
        log.push(TransmitRecord {
            sender_sid,
            msg: msg.code(),
            target_sid,
            reply: None,
        });
        log.len() - 1
    })
}

/// Record the reply of the transmit at `log_index` in the test log.
#[cfg(any(test, feature = "test-support"))]
fn log_transmit_reply(log_index: usize, reply: RadioResponse) {
    TRANSMIT_LOG.with(|log| {
        if let Some(record) = log.borrow_mut().get_mut(log_index) {
            record.reply = Some(reply.code());
        }
    });
}

/// [`transmit`] of AnimStop (0x0D): no sender bookkeeping, and its one
/// receiver arm ([`receive::anim_stop_receive`]) changes nothing, so it
/// needs no more than the objects and their types.
fn transmit_anim_stop(
    substrate: &crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sender_sid: u64,
    target_sid: u64,
    rules: &RuleSet,
) -> RadioResponse {
    #[cfg(any(test, feature = "test-support"))]
    let log_index = log_transmit(sender_sid, RadioMessage::AnimStop, target_sid);
    let reply = receive::anim_stop_receive(
        substrate,
        interner,
        target_sid,
        as_techno(&substrate.entities, sender_sid),
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    log_transmit_reply(log_index, reply);
    reply
}

/// [`transmit_to_contact`] of AnimStop (0x0D), for a sender that does not
/// hold the whole world.
pub(crate) fn transmit_anim_stop_to_contact(
    substrate: &crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sender_sid: u64,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(target_sid) = first_contact(&substrate.entities, sender_sid) else {
        return RadioResponse::None;
    };
    transmit_anim_stop(substrate, interner, sender_sid, target_sid, rules)
}

/// `RadioClass @ 0x0065ACB0` (vtable +0x274): transmit to `Contacts[0]`, or
/// answer 0 without dispatching when that slot is null.
pub(crate) fn transmit_to_contact(
    sim: &mut Simulation,
    sender_sid: u64,
    msg: RadioMessage,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(target_sid) = first_contact(&sim.substrate.entities, sender_sid) else {
        return RadioResponse::None;
    };
    transmit(
        sim,
        sender_sid,
        target_sid,
        msg,
        RadioPayload::default(),
        rules,
        effects,
    )
}

/// `Contacts[0]`, the receiver of [`transmit_to_contact`] (`0x0065ACB0`).
fn first_contact(entities: &EntityStore, sender_sid: u64) -> Option<u64> {
    entities
        .get(sender_sid)
        .and_then(|sender| sender.seldom.radio_contacts.slot(0))
}

///As_Techno40DD70, shared by radio sender filtering and UnitPerCell's
///destination RTTI gate. Unit/Aircraft/Building/Infantry are the four accepted
///native identities; a Cell or another non-entity registry is not a Techno.
pub(crate) fn as_techno(entities: &EntityStore, id: u64) -> Option<u64> {
    match entities.get(id)?.category() {
        EntityCategory::Unit
        | EntityCategory::Infantry
        | EntityCategory::Structure
        | EntityCategory::Aircraft => Some(id),
    }
}

/// HELLO sender side, `0x0065A9ED..0x0065AA72`: a target already in a slot
/// answers ROGER without a dispatch. Otherwise the first null slot is chosen;
/// with none, the sender first transmits OVER_OUT to `Contacts[0]` and reuses
/// slot 0 (the old link breaks even when this HELLO then fails). A receiver
/// ROGER stores the target in that slot; any other answer returns NEGATORY.
fn transmit_hello(
    sim: &mut Simulation,
    sender_sid: u64,
    target_sid: u64,
    filtered: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(sender) = sim.substrate.entities.get(sender_sid) else {
        return RadioResponse::Negatory;
    };
    if sender.seldom.radio_contacts.contains(target_sid) {
        return RadioResponse::Roger;
    }
    let slot = match sender.seldom.radio_contacts.first_free() {
        Some(slot) => slot,
        None => {
            if let Some(evicted) = sender.seldom.radio_contacts.slot(0) {
                transmit(
                    sim,
                    sender_sid,
                    evicted,
                    RadioMessage::Break,
                    RadioPayload::default(),
                    rules,
                    effects,
                );
            }
            0
        }
    };
    let response = receive_radio(
        sim,
        target_sid,
        filtered,
        RadioMessage::Hello,
        RadioPayload::default(),
        rules,
        effects,
    );
    if response != RadioResponse::Roger {
        return RadioResponse::Negatory;
    }
    if let Some(sender) = sim.substrate.entities.get_mut(sender_sid) {
        let note = sender.note_names();
        sender.seldom.radio_contacts.fill(slot, target_sid, note);
    }
    RadioResponse::Roger
}

/// OVER_OUT sender side, `0x0065A99C..0x0065A9DB`: null EVERY sender slot
/// holding the target, then return the receiver's answer to its teardown.
fn transmit_over_out(
    sim: &mut Simulation,
    sender_sid: u64,
    target_sid: u64,
    filtered: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    if let Some(sender) = sim.substrate.entities.get_mut(sender_sid) {
        while sender.seldom.radio_contacts.remove(target_sid).is_some() {}
    }

    #[cfg(any(test, feature = "test-support"))]
    record_test_event(RadioTestEvent::SenderBreakCleared {
        sender_sid,
        target_sid,
    });
    #[cfg(any(test, feature = "test-support"))]
    sim.trace_lifecycle_for_test(LifecycleTestEvent::BreakSenderCleared { target: target_sid });

    receive_radio(
        sim,
        target_sid,
        filtered,
        RadioMessage::Break,
        RadioPayload::default(),
        rules,
        effects,
    )
}

/// A radio message sent from one entity to another. Discriminant = wire opcode.
///
/// Only codes that are sent in stock YR are modelled. Codes marked
/// `name inferred` are behaviour-named (not confirmed wire-string literals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RadioMessage {
    Hello = 0x02,
    Break = 0x03,
    /// Hold still: a Carryall about to lift a Unit sends it
    /// (`0x00416EC3`); the Unit drops its destination and Target, queues
    /// Sleep and tethers itself to the sender (`0x0073750A`).
    HoldStill = 0x07, // name inferred
    /// Infantry arrival51A80C: the common Techno receiver untethers the
    /// sender and then sends BREAK (`0x006F4C29..0x006F4C47`).
    RequestClearance = 0x08,
    /// ExitObject444DD9 asks the GI to transmit TETHER back. Techno's
    /// shared7/9/0x16 arm6F4C6F returns ROGER after that nested exchange.
    TetherBack = 0x09,
    DockApproach = 0x0B, // name inferred
    DockArrived = 0x0C,  // name inferred
    /// Historical name: Object5F5374 invokes the receiver's Mark(2), then
    /// answers ROGER regardless of Mark's result. Techno Mark6F4A91 emits it
    /// to the first contact while tethered; it does not stop an Anim.
    AnimStop = 0x0D,
    CanDock = 0x0E,
    CanEnter = 0x0F,
    IsUnitLinked = 0x11, // name inferred
    /// MOVE_HERE: the payload target (a cell, or the dock itself) is where
    /// the receiver should be; a Foot already in its cell answers
    /// [`RadioResponse::AlreadyThere`] (`0x004D9139`).
    MoveToCell = 0x12,
    /// "Do you need to move?": a Foot answers ROGER with no NavCom or a
    /// stopped locomotor, else NEGATORY (`0x004D90E8`).
    NeedToMove = 0x13,
    DockNow = 0x15, // name inferred
    /// Sent by a dock after the tether: a Unit turns to face 0x4000, then
    /// answers with [`RadioMessage::DockNow`] (`0x007376AD`).
    PrepareToDock = 0x16, // name inferred
    /// Broadcast by a building being sold (`BuildingClass::Mission_Selling`,
    /// `0x0044AB5A..0x0044AB68`): a harvester mid-unload drops its latch and
    /// turns to Harvest (Unit `0x00737A98`); a Foot leaves or parks on Guard
    /// (`0x004D902B`).
    RunAway = 0x17, // name inferred
    /// Techno+0x418 tether: the receiver sets its flag and sends the message
    /// back (`0x006F4B1F`), so both ends end up tethered.
    Tether = 0x18, // name inferred
    /// Clears the tether on both ends (`0x006F4B8D`).
    Untether = 0x19, // name inferred
    SecondaryLockSet = 0x1A, // name inferred
    SecondaryLockClear = 0x1B, // name inferred
    RepairTick = 0x1C,
    /// A reload dock's "are you ready to go?" (Building Mission_Repair
    /// `0x0044C873`): an aircraft answers ROGER with no Target and its Ammo
    /// full (`0x00419153`).
    QueryReloaded = 0x1D, // name inferred
    DeploySetNav = 0x1E, // name inferred
    /// A reload dock's one-round reload (`0x0044C8DF`): a Techno at its
    /// type's `Ammo=` answers NEGATORY, else takes one round and answers
    /// ROGER (`0x006F4C9C`).
    Reload = 0x1F, // name inferred
    IsRepairing = 0x22,
    IsOccupied = 0x23,
    /// "Will you be lifted?": a Carryall asks the Unit it will tote
    /// (`0x00416E84`); the Unit's answer is `0x0073745C`.
    WantRide = 0x24, // name inferred
}
// Deliberately omitted: 0x10 RESERVE_DOCK (a mission-queue verb argument, not a
// wire message).

impl RadioMessage {
    /// The wire opcode byte.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// The reply returned by a `receive_radio` handler. Discriminant = wire opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RadioResponse {
    None = 0,
    Roger = 1,
    Negatory = 0x0A,
    /// DOCKING echoed back: a transport answers it once it has taken the
    /// sender as its own destination (Unit `0x00737955`, `0x00737984`). The
    /// Infantry destination setter then returns before Foot's setter
    /// (`0x0051ACF4`); Mission_Enter treats it as a refusal.
    Docking = 0x0E,
    /// A Foot's answer to MOVE_HERE when it already stands in the cell.
    AlreadyThere = 0x14, // name inferred
    Queued = 0x17,
    InsufficientFunds = 0x20,
    RepairComplete = 0x21,
    /// Aircraft DOCK_NOW returns the literal 5, including for a null sender
    /// (`AircraftClass::Receive_Radio @ 0x0041938E`). Its callers distinguish
    /// it from ROGER; no additional meaning is inferred from the number.
    Code5 = 5,
}

impl RadioResponse {
    /// The wire opcode byte.
    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// Optional data carried alongside a radio message (e.g. the MOVE_HERE goal).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RadioPayload {
    /// The `AbstractClass*` the message's parameter points at, when it carries
    /// one: a refinery's pad cell or a helipad itself for MOVE_HERE.
    pub target: Option<crate::sim::components::NavTargetRef>,
    /// The bounded Find_Docking_Bay wide scan's native A8E7AC context.
    /// Only CAN_LOAD consumes it; it is a query argument, never saved state.
    ignore_dock_capacity: bool,
}

impl RadioPayload {
    pub(crate) fn docking_query(wide: bool) -> Self {
        Self {
            ignore_dock_capacity: wide,
            ..Self::default()
        }
    }
}

#[test]
fn message_codes_match_wire_opcodes() {
    assert_eq!(RadioMessage::Hello.code(), 0x02);
    assert_eq!(RadioMessage::Break.code(), 0x03);
    assert_eq!(RadioMessage::TetherBack.code(), 0x09);
    assert_eq!(RadioMessage::CanDock.code(), 0x0E);
    assert_eq!(RadioMessage::DockNow.code(), 0x15);
    assert_eq!(RadioMessage::IsOccupied.code(), 0x23);
}

#[test]
fn response_codes_match_wire_opcodes() {
    assert_eq!(RadioResponse::None.code(), 0);
    assert_eq!(RadioResponse::Roger.code(), 1);
    assert_eq!(RadioResponse::Code5.code(), 5);
    assert_eq!(RadioResponse::Negatory.code(), 0x0A);
    assert_eq!(RadioResponse::AlreadyThere.code(), 0x14);
    assert_eq!(RadioResponse::Queued.code(), 0x17);
    assert_eq!(RadioResponse::InsufficientFunds.code(), 0x20);
    assert_eq!(RadioResponse::RepairComplete.code(), 0x21);
}
