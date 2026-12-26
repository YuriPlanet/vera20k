//! A2 ingress boundaries. The native receipt journal observes the existing
//! synchronous command receiver. The detached mailbox is a transport
//! component for the next (async) phase, NOT a second world-write path.
//! Neither is a deterministic guest-readable state or part of save/hash.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use vera20k_wasm_ext::Order;
use crate::sim::ext_state::{DispatchState, ModuleSource, OrderReceipt, OrderTicket, PendingOrder};
use crate::sim::world::Simulation;

const HISTORY_PER_SEAT: usize = 4096;
/// Transport memory bounds, in entries and aggregate unit handles (retained
/// terminal receipts count until ack). Independent of frame or send rate.
const MAX_MAIL_ENTRIES: usize = 4096;
const MAX_MAIL_UNIT_ENTRIES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequencedReceipt { pub sequence: u64, pub receipt: OrderReceipt }

#[derive(Default)]
struct SeatJournal { sequence: u64, recent: VecDeque<SequencedReceipt> }

#[derive(Default)]
pub(super) struct ReceiptJournal { by_seat: BTreeMap<u8, SeatJournal> }

impl ReceiptJournal {
    pub(super) fn latest_cursor(&self, seat: u8) -> u64 {
        self.by_seat.get(&seat).map_or(0, |journal| journal.sequence)
    }

    pub(super) fn push(&mut self, receipt: OrderReceipt) {
        let ModuleSource::Bot(seat) = receipt.ticket.source else { return; };
        let journal = self.by_seat.entry(seat).or_default();
        // Runtime sequence cannot be used in a different match or restored
        // runtime. Overflow is not a realistic match duration.
        let Some(sequence) = journal.sequence.checked_add(1) else { return; };
        journal.sequence = sequence;
        if journal.recent.len() == HISTORY_PER_SEAT { let _ = journal.recent.pop_front(); }
        journal.recent.push_back(SequencedReceipt { sequence, receipt });
    }
    fn page(&self, seat: u8, house: usize, after: u64, capacity: usize) -> ReceiptPage {
        let Some(journal) = self.by_seat.get(&seat) else {
            return ReceiptPage { gap: after != 0, next: 0, receipts: Vec::new() };
        };
        let floor = journal.recent.front().map_or(journal.sequence, |first| first.sequence - 1);
        if after < floor || after > journal.sequence {
            // Explicit resync; don't silently report an empty successful read.
            return ReceiptPage { gap: true, next: floor, receipts: Vec::new() };
        }
        let mut next = after;
        let mut receipts = Vec::new();
        for item in journal.recent.iter().filter(|item| item.sequence > after) {
            if receipts.len() == capacity { break; }
            next = item.sequence;
            if item.receipt.ticket.house == house { receipts.push(*item); }
        }
        ReceiptPage { gap: false, next, receipts }
    }
}

#[derive(Debug)]
pub struct ReceiptPage {
    pub gap: bool,
    pub next: u64,
    pub receipts: Vec<SequencedReceipt>,
}

/// Trusted simulation-owner diagnostic. The source must come from host
/// authentication, not user input. Not an ABI import. After restore/reset,
/// consumers must explicitly reset their cursors. This bounded diagnostic
/// is not the durable per-command receipt store required for A4.
pub fn recent_receipts(
    sim: &Simulation, seat: u8, after: u64, capacity: usize,
) -> Option<ReceiptPage> {
    let claims = sim.ext_modules().claims();
    if !claims.bot_policy_of_seat(seat).is_some_and(
        crate::skirmish_launch::BotSeatPolicy::is_standard_player,
    ) { return None; }
    let house = claims.bot_house(seat)?;
    let runtime = super::ext_runtime(sim.ext_modules())?;
    Some(runtime.receipt_journal.page(seat, house, after, capacity.clamp(1, HISTORY_PER_SEAT)))
}

pub(super) fn cancelled_orders(
    source: ModuleSource, frame: u32, orders: Vec<PendingOrder>,
) -> Vec<OrderReceipt> {
    if !source.is_bot() { return Vec::new(); }
    let mut by_frame = BTreeMap::<u32, u32>::new();
    orders.into_iter().map(|order| {
        let ordinal = by_frame.entry(order.frame).or_default();
        let receipt = OrderReceipt {
            ticket: OrderTicket { source, house: order.house, frame: order.frame, ordinal: *ordinal },
            dispatch_frame: frame, requested: order.units.len().max(1),
            applied: 0, refused: 0, state: DispatchState::Cancelled,
        };
        *ordinal = ordinal.saturating_add(1);
        receipt
    }).collect()
}

// The mailbox below is owner/producer transport only. It is deliberately not
// installed in the simulation or lockstep network. A3 can bind it to a
// controller worker after deciding canonical authority and persistence.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MailTicket { generation: u64, sequence: u64 }
impl MailTicket {
    pub fn generation(self) -> u64 { self.generation }
    pub fn sequence(self) -> u64 { self.sequence }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal { pub observed_frame: u32, pub grant_generation:u64, pub order: Order }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailError {
    Busy, Poisoned, Revoked, StaleFrame, SequenceGap, Conflict, Backpressure,
    RetiredOrUnknown, Invalid, NotSealed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailAdmission { Queued(MailTicket), Duplicate(MailTicket) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailOutcome { Applied, Refused, Cancelled, Indeterminate }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailStatus { Queued, Sealed, Executing, Terminal(MailOutcome) }

struct Entry { proposal: Arc<Proposal>, status: MailStatus }
struct Mailbox {
    generation: u64,
    next: u64,
    earliest_frame: u32,
    latest_frame: u32,
    capacity: usize,
    unit_entries: usize,
    ready: Vec<MailTicket>,
    journal: BTreeMap<MailTicket, Entry>,
}

type Shared = Arc<Mutex<Mailbox>>;
fn try_state(shared: &Shared) -> Result<MutexGuard<'_, Mailbox>, MailError> {
    shared.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => MailError::Busy,
        TryLockError::Poisoned(_) => MailError::Poisoned,
    })
}

/// Only the canonical simulation owner holds this endpoint. No Clone.
/// Every operation uses try_lock; a busy caller must retry in a later safe
/// point, never wait, and may not dispatch if authority was invalidated.
pub struct IngressOwner { shared: Shared }

/// Producer handles never carry a caller-chosen seat or generation. Old
/// handles can read/ack their own retained receipts, never send new work
/// after successful generation rotation. Multiple clones share sequencing.
#[derive(Clone)]
pub struct IngressProducer { shared: Shared, generation: u64 }

impl IngressOwner {
    /// Capacity bounds journal entries, including unacknowledged terminal
    /// receipts. There is no per-frame artificial send quota.
    pub fn new(capacity: usize, frame: u32) -> Result<(Self, IngressProducer), MailError> {
        Self::new_with_watermark(capacity, frame, 1, 0)
    }

    /// A fresh transport for a new controller epoch. No old endpoint shares
    /// this mailbox; a retired ticket cannot acquire a new execution path.
    pub(super) fn new_with_watermark(capacity: usize, frame: u32, generation: u64, next: u64)
        -> Result<(Self, IngressProducer), MailError>
    {
        if capacity == 0 || capacity > MAX_MAIL_ENTRIES || generation == 0
            || next > i64::MAX as u64 { return Err(MailError::Invalid); }
        let shared = Arc::new(Mutex::new(Mailbox {
            generation, next, earliest_frame: frame, latest_frame: frame,
            capacity, unit_entries: 0, ready: Vec::new(), journal: BTreeMap::new(),
        }));
        Ok((Self { shared: Arc::clone(&shared) }, IngressProducer { shared, generation }))
    }

    /// Only a fully settled mailbox (including all guest acknowledgements)
    /// can be checkpointed without a durable pending-command journal.
    pub(super) fn try_empty_watermark(&self) -> Result<Option<u64>, MailError> {
        let state = try_state(&self.shared)?;
        Ok((state.journal.is_empty() && state.ready.is_empty()).then_some(state.next))
    }

    /// Owner-set observation window. Reset/wrap requires a new generation;
    /// late submissions outside this window are never accepted.
    pub fn try_advance_window(&mut self, earliest: u32, latest: u32) -> Result<(), MailError> {
        let mut state = try_state(&self.shared)?;
        if earliest > latest || earliest < state.earliest_frame || latest < state.latest_frame {
            return Err(MailError::Invalid);
        }
        state.earliest_frame = earliest;
        state.latest_frame = latest;
        Ok(())
    }

    /// Atomically detach precisely the ready set at a simulation safe point.
    /// Work coming after this swap belongs to the next batch. No user
    /// callbacks, native command execution, or I/O occur under this lock.
    pub fn try_seal(&mut self) -> Result<Vec<(MailTicket, Arc<Proposal>)>, MailError> {
        let mut state = try_state(&self.shared)?;
        let keys = std::mem::take(&mut state.ready);
        let mut batch = Vec::with_capacity(keys.len());
        for key in keys {
            let entry = state.journal.get_mut(&key).expect("ready journal invariant");
            entry.status = MailStatus::Sealed;
            batch.push((key, Arc::clone(&entry.proposal)));
        }
        Ok(batch)
    }

    /// Owner checks this plus the *actual* current world/seat grant before
    /// dispatching. A stale observation window is rechecked at execution.
    /// This is only a transport check, never sufficient world authority.
    pub fn try_admit_sealed(&mut self, key: MailTicket) -> Result<(), MailError> {
        let mut state = try_state(&self.shared)?;
        if key.generation != state.generation { return Err(MailError::Revoked); }
        let (earliest, latest) = (state.earliest_frame, state.latest_frame);
        let entry = state.journal.get_mut(&key).ok_or(MailError::RetiredOrUnknown)?;
        if entry.status != MailStatus::Sealed { return Err(MailError::NotSealed); }
        if entry.proposal.observed_frame < earliest || entry.proposal.observed_frame > latest {
            return Err(MailError::StaleFrame);
        }
        // One-shot claim, so a repeated attempt cannot execute again.
        entry.status = MailStatus::Executing;
        Ok(())
    }

    /// Record only actual owner result. Repeating the same completion is
    /// idempotent; a different result cannot overwrite an existing terminal.
    /// Busy is explicit: the owner retains and retries the result, not the
    /// command. A worker must not be allowed to call this endpoint.
    pub fn try_complete(&mut self, key: MailTicket, outcome: MailOutcome) -> Result<(), MailError> {
        let mut state = try_state(&self.shared)?;
        let entry = state.journal.get_mut(&key).ok_or(MailError::RetiredOrUnknown)?;
        match entry.status {
            MailStatus::Terminal(old) if old == outcome => Ok(()),
            MailStatus::Terminal(_) => Err(MailError::Conflict),
            MailStatus::Executing => { entry.status = MailStatus::Terminal(outcome); Ok(()) }
            MailStatus::Sealed if outcome != MailOutcome::Applied => {
                entry.status = MailStatus::Terminal(outcome); Ok(())
            }
            MailStatus::Queued | MailStatus::Sealed => Err(MailError::NotSealed),
        }
    }

    /// Owner authority change. Previously accepted pending/sealed entries
    /// get explicit cancelled receipts; terminal ones stay unchanged.
    /// An already claimed but uncompleted command becomes Indeterminate,
    /// never falsely Cancelled. External/native authority cannot rely solely
    /// on this local mailbox.
    pub fn try_rotate(&mut self, frame: u32) -> Result<IngressProducer, MailError> {
        let mut state = try_state(&self.shared)?;
        let generation = state.generation.checked_add(1).ok_or(MailError::Invalid)?;
        for entry in state.journal.values_mut() {
            match entry.status {
                MailStatus::Executing => entry.status = MailStatus::Terminal(MailOutcome::Indeterminate),
                MailStatus::Queued | MailStatus::Sealed => {
                    entry.status = MailStatus::Terminal(MailOutcome::Cancelled);
                }
                MailStatus::Terminal(_) => {}
            }
        }
        state.ready.clear();
        state.generation = generation;
        state.next = 0;
        state.earliest_frame = frame;
        state.latest_frame = frame;
        Ok(IngressProducer { shared: Arc::clone(&self.shared), generation })
    }
}

impl IngressProducer {
    pub(super) fn try_empty_watermark(&self) -> Result<Option<u64>, MailError> {
        let state = try_state(&self.shared)?;
        if state.generation != self.generation { return Err(MailError::Revoked); }
        Ok((state.journal.is_empty() && state.ready.is_empty()).then_some(state.next))
    }

    pub fn try_submit(&self, sequence: u64, proposal: Proposal) -> Result<MailAdmission, MailError> {
        let mut state = try_state(&self.shared)?;
        if self.generation != state.generation { return Err(MailError::Revoked); }
        let key = MailTicket { generation: self.generation, sequence };
        if sequence < state.next {
            return match state.journal.get(&key) {
                Some(entry) if entry.proposal.as_ref() == &proposal => Ok(MailAdmission::Duplicate(key)),
                Some(_) => Err(MailError::Conflict),
                None => Err(MailError::RetiredOrUnknown),
            };
        }
        if sequence != state.next { return Err(MailError::SequenceGap); }
        if proposal.observed_frame < state.earliest_frame
            || proposal.observed_frame > state.latest_frame { return Err(MailError::StaleFrame); }
        if proposal.order.units.len() > Order::MAX_UNITS { return Err(MailError::Invalid); }
        let units = state.unit_entries.saturating_add(proposal.order.units.len());
        if state.journal.len() >= state.capacity || units > MAX_MAIL_UNIT_ENTRIES {
            return Err(MailError::Backpressure);
        }
        let next = state.next.checked_add(1).ok_or(MailError::Invalid)?;
        let _ = state.journal.insert(key, Entry { proposal: Arc::new(proposal), status: MailStatus::Queued });
        state.unit_entries = units;
        state.ready.push(key);
        state.next = next;
        Ok(MailAdmission::Queued(key))
    }

    pub fn try_receipt(&self, sequence: u64) -> Result<MailStatus, MailError> {
        let state = try_state(&self.shared)?;
        let key = MailTicket { generation: self.generation, sequence };
        state.journal.get(&key).map(|entry| entry.status).ok_or(MailError::RetiredOrUnknown)
    }

    /// Acknowledge a terminal receipt only. A retry after ack is explicitly
    /// retired, never re-enqueued. Current generation watermark is retained.
    pub fn try_ack(&self, sequence: u64) -> Result<(), MailError> {
        let mut state = try_state(&self.shared)?;
        let key = MailTicket { generation: self.generation, sequence };
        match state.journal.get(&key).map(|entry| entry.status) {
            Some(MailStatus::Terminal(_)) => {
                let entry = state.journal.remove(&key).expect("queried receipt");
                state.unit_entries -= entry.proposal.order.units.len();
                Ok(())
            }
            Some(_) => Err(MailError::NotSealed),
            None => Err(MailError::RetiredOrUnknown),
        }
    }
}

#[cfg(all(test, tests_sim_ext))]
mod tests {
    use super::*;

    fn proposal(frame: u32, target: i64) -> Proposal {
        Proposal { observed_frame: frame, grant_generation:0, order: Order { kind: 0, target, value: 0, units: vec![1] } }
    }

    #[test]
    fn ingress_fresh_epoch_preserves_retired_watermark() {
        let (mut owner, old) = IngressOwner::new(4, 10).unwrap();
        let MailAdmission::Queued(ticket) = old.try_submit(0, proposal(10, 1)).unwrap() else { panic!() };
        assert_eq!(owner.try_empty_watermark(), Ok(None));
        owner.try_seal().unwrap();
        owner.try_admit_sealed(ticket).unwrap();
        owner.try_complete(ticket, MailOutcome::Applied).unwrap();
        old.try_ack(0).unwrap();
        assert_eq!(owner.try_empty_watermark(), Ok(Some(1)));
        let _ = owner.try_rotate(11).unwrap();
        assert_eq!(old.try_submit(1, proposal(11, 2)), Err(MailError::Revoked));
        let (new_owner, new) = IngressOwner::new_with_watermark(4, 11, 2, 1).unwrap();
        assert_eq!(new_owner.try_empty_watermark(), Ok(Some(1)));
        assert_eq!(new.try_submit(0, proposal(11, 3)), Err(MailError::RetiredOrUnknown));
        let MailAdmission::Queued(ticket) = new.try_submit(1, proposal(11, 4)).unwrap() else { panic!() };
        assert_eq!((ticket.generation(), ticket.sequence()), (2, 1));
    }

    #[test]
    fn ingress_mailbox_seals_and_deduplicates_with_explicit_capacity() {
        let (mut owner, producer) = IngressOwner::new(2, 30).unwrap();
        let second = producer.clone();
        let first = proposal(30, 101);
        let MailAdmission::Queued(a) = producer.try_submit(0, first.clone()).unwrap() else { panic!() };
        assert_eq!(second.try_submit(0, first.clone()), Ok(MailAdmission::Duplicate(a)));
        assert_eq!(second.try_submit(0, proposal(30, 102)), Err(MailError::Conflict));
        assert_eq!(producer.try_submit(2, first.clone()), Err(MailError::SequenceGap));
        assert_eq!(producer.try_submit(1, proposal(29, 101)), Err(MailError::StaleFrame));
        let batch = owner.try_seal().unwrap();
        assert_eq!(batch, vec![(a, Arc::new(first.clone()))]);
        let MailAdmission::Queued(b) = second.try_submit(1, proposal(30, 103)).unwrap() else { panic!() };
        assert_eq!(producer.try_submit(2, first.clone()), Err(MailError::Backpressure));
        assert_eq!(producer.try_receipt(0), Ok(MailStatus::Sealed));
        assert_eq!(producer.try_ack(0), Err(MailError::NotSealed));
        assert_eq!(owner.try_admit_sealed(a), Ok(()));
        assert_eq!(owner.try_admit_sealed(a), Err(MailError::NotSealed));
        assert_eq!(owner.try_complete(a, MailOutcome::Applied), Ok(()));
        assert_eq!(owner.try_complete(a, MailOutcome::Applied), Ok(()));
        assert_eq!(owner.try_complete(a, MailOutcome::Refused), Err(MailError::Conflict));
        assert_eq!(owner.try_seal().unwrap(), vec![(b, Arc::new(proposal(30, 103)))]);
        assert_eq!(producer.try_submit(2, first.clone()), Err(MailError::Backpressure));
        assert_eq!(producer.try_ack(0), Ok(()));
        assert_eq!(producer.try_submit(0, first.clone()), Err(MailError::RetiredOrUnknown));
        assert!(matches!(producer.try_submit(2, first), Ok(MailAdmission::Queued(_))));
    }

    #[test]
    fn ingress_mailbox_rechecks_generation_and_never_waits_on_lock() {
        let (mut owner, old) = IngressOwner::new(4, 10).unwrap();
        let shared = Arc::clone(&owner.shared);
        // Deterministic contention oracle; no timings/racy sleeps needed.
        let lock = shared.lock().unwrap();
        assert_eq!(old.try_submit(0, proposal(10, 1)), Err(MailError::Busy));
        assert_eq!(owner.try_seal(), Err(MailError::Busy));
        drop(lock);
        let MailAdmission::Queued(a) = old.try_submit(0, proposal(10, 1)).unwrap() else { panic!() };
        let _ = owner.try_seal().unwrap();
        owner.try_advance_window(11, 12).unwrap();
        assert_eq!(owner.try_admit_sealed(a), Err(MailError::StaleFrame));
        assert_eq!(owner.try_complete(a, MailOutcome::Refused), Ok(()));
        let MailAdmission::Queued(b) = old.try_submit(1, proposal(12, 2)).unwrap() else { panic!() };
        let MailAdmission::Queued(c) = old.try_submit(2, proposal(12, 3)).unwrap() else { panic!() };
        let _ = owner.try_seal().unwrap();
        owner.try_admit_sealed(c).unwrap();
        let new = owner.try_rotate(12).unwrap();
        assert_eq!(old.try_receipt(0), Ok(MailStatus::Terminal(MailOutcome::Refused)));
        assert_eq!(old.try_receipt(1), Ok(MailStatus::Terminal(MailOutcome::Cancelled)));
        assert_eq!(old.try_receipt(2), Ok(MailStatus::Terminal(MailOutcome::Indeterminate)));
        assert_eq!(owner.try_admit_sealed(b), Err(MailError::Revoked));
        assert_eq!(old.try_submit(3, proposal(12, 3)), Err(MailError::Revoked));
        let MailAdmission::Queued(new_key) = new.try_submit(0, proposal(12, 3)).unwrap() else { panic!() };
        assert_ne!(new_key.generation(), a.generation());
        assert_eq!(new.try_receipt(0), Ok(MailStatus::Queued));
        assert_eq!(old.try_receipt(0), Ok(MailStatus::Terminal(MailOutcome::Refused)));
    }

    #[test]
    fn ingress_native_receipt_journal_reports_resync_gap() {
        let mut journal = ReceiptJournal::default();
        for ordinal in 0..=HISTORY_PER_SEAT {
            journal.push(OrderReceipt {
                ticket: OrderTicket { source: ModuleSource::Bot(0), house: 0, frame: 1, ordinal: ordinal as u32 },
                dispatch_frame: 2, requested: 1, applied: 1, refused: 0,
                state: DispatchState::ReceiverResults,
            });
        }
        let lost = journal.page(0, 0, 0, 128);
        assert!(lost.gap);
        assert_eq!(lost.next, 1);
        let page = journal.page(0, 0, lost.next, 2);
        assert!(!page.gap);
        assert_eq!(page.receipts.len(), 2);
        assert_eq!(page.receipts[0].receipt.ticket.ordinal, 1);
        assert_eq!(journal.page(1, 1, 0, 2).receipts.len(), 0);
        assert!(journal.page(0, 0, u64::MAX, 2).gap);
    }
}
