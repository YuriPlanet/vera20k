// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! R24-I3 experimental room automation agreement and committed-input ledger.
//! This is not a new native opcode. A live transport must carry provenance
//! alongside committed records before it may enable a network Guest.
//! Never use local wall-clock or a Worker outcome to modify shared simulation.
use std::collections::BTreeMap;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use crate::sim::command::{CommandRecord, MegaMissionOrder, MegaMissionRecord, COMMAND_RECORD_LEN};

const MAX_PENDING: usize = 64;
const MAGIC: &[u8; 4] = b"VAP1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AutomationPolicy {
    pub room_nonce: [u8; 16],
    pub room_revision: u64,
    pub authority_row: u8,
    pub sender: i8,
    pub guest_sha256: [u8; 32],
}

impl AutomationPolicy {
    pub(super) fn valid(self) -> bool {
        self.room_nonce != [0; 16] && self.guest_sha256 != [0; 32]
            && self.authority_row < 32 && (0..32).contains(&self.sender)
    }
    pub(super) fn append_identity(self, out: &mut Vec<u8>) {
        out.extend(MAGIC);
        // I3 reference-only peers must not certify a live tagged-stream room.
        out.extend(b"VAT1");
        out.extend(self.room_nonce);
        out.extend(self.room_revision.to_le_bytes());
        out.extend([self.authority_row, self.sender as u8]);
        out.extend(self.guest_sha256);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationError {
    Disabled, Unreleased, Authority, Revoked, GuestMismatch, WrongMatch,
    StaleEpoch, Sequence, Capacity, InvalidRecord, CommitOrder,
    UnknownTicket, DuplicateReceipt, NotExecuted,
}

/// Only LiveCommandSession can create this lifetime owner. A lease is for
/// a single launch, never reissued after a failure or retirement.
#[derive(Debug)]
pub(super) struct LeaseOwner {
    active: Arc<AtomicBool>,
    issued: bool,
}

impl Default for LeaseOwner {
    fn default() -> Self {
        Self { active: Arc::new(AtomicBool::new(true)), issued: false }
    }
}
impl LeaseOwner {
    pub(super) fn revoke(&self) { self.active.store(false, Ordering::Release); }
    pub(super) fn active(&self) -> bool { self.active.load(Ordering::Acquire) }
    pub(super) fn owns(&self, lease:&AuthorityLease) -> bool {
        self.active() && Arc::ptr_eq(&self.active,&lease.active)
    }
    pub(super) fn issue(&mut self, identity: [u8; 32], policy: AutomationPolicy,
        local: i8, guest: &[u8]) -> Result<AuthorityLease, AutomationError> {
        if !self.active() { return Err(AutomationError::Revoked); }
        if local != policy.sender { return Err(AutomationError::Authority); }
        if self.issued { return Err(AutomationError::Revoked); }
        if crate::util::sha256::sha256_bytes(guest) != policy.guest_sha256 {
            return Err(AutomationError::GuestMismatch);
        }
        self.issued = true;
        Ok(AuthorityLease { active: Arc::clone(&self.active), identity, sender: local })
    }
}
impl Drop for LeaseOwner {
    fn drop(&mut self) { self.revoke(); }
}

/// A non-cloneable local proof, not a wire credential or simulation field.
/// The live session owns revocation; dropping it invalidates this proof.
pub struct AuthorityLease {
    active: Arc<AtomicBool>,
    identity: [u8; 32],
    sender: i8,
}
impl AuthorityLease {
    pub fn valid(&self) -> bool { self.active.load(Ordering::Acquire) }
    pub fn identity(&self) -> [u8; 32] { self.identity }
    pub fn sender(&self) -> i8 { self.sender }
    pub(crate) fn live_guard(&self) -> Arc<AtomicBool> { Arc::clone(&self.active) }
}
impl Drop for AuthorityLease {
    fn drop(&mut self) { self.active.store(false, Ordering::Release); }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket {
    pub epoch: u64,
    pub sequence: u64,
}

/// The agreed transport adapter must attach this to the canonical committed
/// input index, AFTER native retiming. It does not replace CommandRecord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub identity: [u8; 32],
    pub sender: i8,
    pub ticket: Ticket,
    pub frame: u32,
    pub index: u32,
    pub record: CommandRecord,
}

impl Provenance {
    pub const WIRE_LEN: usize = 4 + 32 + 1 + 8 + 8 + 4 + 4 + COMMAND_RECORD_LEN;
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::WIRE_LEN);
        out.extend(MAGIC);
        out.extend(self.identity);
        out.push(self.sender as u8);
        out.extend(self.ticket.epoch.to_le_bytes());
        out.extend(self.ticket.sequence.to_le_bytes());
        out.extend(self.frame.to_le_bytes());
        out.extend(self.index.to_le_bytes());
        out.extend(self.record.as_bytes());
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, AutomationError> {
        if bytes.len() != Self::WIRE_LEN || !bytes.starts_with(MAGIC) {
            return Err(AutomationError::InvalidRecord);
        }
        let u64_at = |i| u64::from_le_bytes(bytes[i..i+8].try_into().expect("fixed width"));
        let u32_at = |i| u32::from_le_bytes(bytes[i..i+4].try_into().expect("fixed width"));
        Ok(Self {
            identity: bytes[4..36].try_into().expect("fixed width"),
            sender: bytes[36] as i8,
            ticket: Ticket { epoch: u64_at(37), sequence: u64_at(45) },
            frame: u32_at(53), index: u32_at(57),
            record: CommandRecord::decode_exact(&bytes[61..]).map_err(|_| AutomationError::InvalidRecord)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution { Applied, Refused, Indeterminate }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Committed,
    Executed(Execution),
}
#[derive(Debug, Clone)]
struct Pending {
    provenance: Provenance,
    result: Receipt,
}

/// Deterministic correlation reference for the eventual committed-stream
/// adapter. Call ONLY from the ordered input stream; a local Worker cannot
/// call this with untrusted provenance and thereby admit a native command.
/// The adapter must supply actual authenticated sender, committed frame,
/// ordinal and bytes independently. A result is not itself world mutation.
#[derive(Debug, Clone)]
pub struct CommittedLedger {
    identity: [u8; 32],
    sender: i8,
    epoch: u64,
    next: u64,
    last_commit: Option<(u32, u32)>,
    enabled: bool,
    pending: BTreeMap<Ticket, Pending>,
}
impl CommittedLedger {
    pub(super) fn new(identity: [u8; 32], policy: AutomationPolicy) -> Self {
        Self { identity, sender: policy.sender, epoch: 1, next: 1,
            last_commit: None, enabled: true, pending: BTreeMap::new() }
    }

    /// Synchronized revocation at an ordered input boundary. Earlier
    /// committed events remain ordinary native events and can settle.
    /// This v1 never re-enables a revoked grant in this match.
    pub fn revoke(&mut self) { self.enabled = false; }
    pub fn pending(&self) -> usize { self.pending.len() }
    pub fn register(&mut self, authenticated_sender: i8, frame: u32, index: u32,
        record: &CommandRecord, provenance: Provenance) -> Result<(), AutomationError> {
        if !self.enabled { return Err(AutomationError::Revoked); }
        if provenance.identity != self.identity { return Err(AutomationError::WrongMatch); }
        if authenticated_sender != self.sender || provenance.sender != self.sender
            || record.house_id() != self.sender { return Err(AutomationError::Authority); }
        if provenance.ticket.epoch != self.epoch { return Err(AutomationError::StaleEpoch); }
        if provenance.ticket.sequence != self.next { return Err(AutomationError::Sequence); }
        if self.pending.len() == MAX_PENDING { return Err(AutomationError::Capacity); }
        if provenance.frame != frame || provenance.index != index
            || provenance.record.as_bytes() != record.as_bytes()
            || record.frame_stamp() != i32::try_from(frame).map_err(|_| AutomationError::InvalidRecord)?
        { return Err(AutomationError::InvalidRecord); }
        // Initial protocol slice permits only a normal native Move. The
        // semantic owner-side authorization is still independently required.
        if !MegaMissionRecord::decode(record).is_some_and(|m| matches!(m.order, MegaMissionOrder::Move { .. })) {
            return Err(AutomationError::InvalidRecord);
        }
        if self.last_commit.is_some_and(|last| last >= (frame,index)) {
            return Err(AutomationError::CommitOrder);
        }
        let next = self.next.checked_add(1).ok_or(AutomationError::Sequence)?;
        self.last_commit = Some((frame,index));
        self.next = next;
        self.pending.insert(provenance.ticket, Pending { provenance, result: Receipt::Committed });
        Ok(())
    }

    /// Called by the real native receiver observer in the committed slot,
    /// not by network ACK, queue admission or inferred physical motion.
    pub fn executed(&mut self, ticket: Ticket, frame: u32, index: u32,
        record: &CommandRecord, applied: bool) -> Result<(), AutomationError> {
        let pending = self.pending.get_mut(&ticket).ok_or(AutomationError::UnknownTicket)?;
        if pending.result != Receipt::Committed { return Err(AutomationError::DuplicateReceipt); }
        if pending.provenance.frame != frame || pending.provenance.index != index
            || pending.provenance.record.as_bytes() != record.as_bytes() {
            return Err(AutomationError::InvalidRecord);
        }
        pending.result = Receipt::Executed(if applied { Execution::Applied } else { Execution::Refused });
        Ok(())
    }
    /// At a completed ordered frame, missing native evidence is not success.
    pub fn finish_frame(&mut self, frame: u32) {
        for pending in self.pending.values_mut() {
            if pending.provenance.frame <= frame && pending.result == Receipt::Committed {
                pending.result = Receipt::Executed(Execution::Indeterminate);
            }
        }
    }
    pub fn receipt(&self, ticket: Ticket) -> Option<Receipt> {
        self.pending.get(&ticket).map(|p| p.result)
    }
    /// Replica ledgers must retire tickets from the same ordered ack event.
    /// A local Guest ack is not a shared event; an eventual adapter must
    /// transport/order it or maintain an independent local receipt cache.
    pub fn acknowledge(&mut self, ticket: Ticket) -> Result<Execution, AutomationError> {
        match self.receipt(ticket).ok_or(AutomationError::UnknownTicket)? {
            Receipt::Committed => Err(AutomationError::NotExecuted),
            Receipt::Executed(result) => {
                self.pending.remove(&ticket);
                Ok(result)
            }
        }
    }
}
