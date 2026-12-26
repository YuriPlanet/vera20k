// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Opt-in LAN provenance envelope for a single native Move packet.
//! The native packet and its source ordinal travel together on the reliable
//! private connection. No second, independently timed metadata channel.
use std::collections::VecDeque;
use crate::net::event_packet::{EventPacketCodec, decode_frame_info};
use crate::sim::command::{CommandRecord, MegaMissionOrder, MegaMissionRecord};
use super::automation::{AuthorityLease, AutomationPolicy, AutomationError, CommittedLedger, Execution, Provenance, Ticket};

const TAG: &[u8;4] = b"VAT1";
const REVOKE: &[u8;4] = b"VAR1";
type Error = AutomationError;

pub(crate) fn is_tag(bytes: &[u8]) -> bool { bytes.starts_with(TAG) }
pub(crate) fn is_revoke(bytes: &[u8]) -> bool { bytes.starts_with(REVOKE) }

fn native_move(record: &CommandRecord) -> Option<MegaMissionRecord> {
    MegaMissionRecord::decode(record).filter(|m| matches!(m.order, MegaMissionOrder::Move { .. }))
}

/// Tagged packets have a single ordinary Move, not a run/cache reference.
/// Decode independently before touching the real receive queue or codec.
fn single_move(packet: &[u8]) -> Result<CommandRecord, Error> {
    let mut records = Vec::new();
    let report = EventPacketCodec::default().decode_packet(packet, |record| {
        records.push(record); true
    }).map_err(|_| Error::InvalidRecord)?;
    if decode_frame_info(packet).is_none() || report.consumed_bytes != packet.len()
        || report.command_count(packet) != 1 || records.len() != 2
        || native_move(&records[1]).is_none() {
        return Err(Error::InvalidRecord);
    }
    Ok(records.pop().expect("one Move"))
}

#[derive(Debug)]
struct Armed {
    record: CommandRecord,
}

#[derive(Debug)]
struct Observed {
    p: Provenance,
    matches: u32,
    applied: bool,
    collision: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeReceipt {
    pub ticket: Ticket,
    pub frame: u32,
    /// Zero-based ordinal of this source's native command stream, not the
    /// global DoList position. Only this restricted adapter interprets it.
    pub source_ordinal: u32,
    pub result: Execution,
}

#[derive(Debug)]
pub(crate) struct TaggedStream {
    identity: [u8;32],
    sender: i8,
    local: i8,
    next: u64,
    ledger: CommittedLedger,
    armed: Option<Armed>,
    observed: VecDeque<Observed>,
    last_tag_frame: Option<u32>,
    last_ordinary_move_frame: Option<u32>,
    local_receipt: Option<NativeReceipt>,
    revoked: bool,
}

impl TaggedStream {
    pub(crate) fn new(identity: [u8;32], policy: AutomationPolicy, local: i8) -> Self {
        Self { identity, sender: policy.sender, local, next: 1,
            ledger: CommittedLedger::new(identity, policy), armed: None, observed: VecDeque::new(), last_tag_frame:None,
            last_ordinary_move_frame: None, local_receipt: None, revoked: false }
    }

    pub(crate) fn armed(&self) -> bool { self.armed.is_some() }

    pub(crate) fn arm(&mut self, lease: &AuthorityLease, record: &CommandRecord) -> Result<Ticket, Error> {
        if self.revoked || !lease.valid() { return Err(Error::Revoked); }
        if self.local != self.sender || lease.sender() != self.sender { return Err(Error::Authority); }
        if lease.identity() != self.identity { return Err(Error::WrongMatch); }
        if self.armed.is_some() || !self.observed.is_empty() || self.local_receipt.is_some() {
            return Err(Error::Capacity);
        }
        if record.house_id() != self.sender || native_move(record).is_none() {
            return Err(Error::InvalidRecord);
        }
        self.armed = Some(Armed { record: record.clone() });
        Ok(Ticket { epoch:1, sequence:self.next })
    }

    /// Only called after the owner synchronously failed to enqueue; never
    /// removes a record from the native queue or cancels an accepted packet.
    pub(crate) fn cancel_unqueued(&mut self, ticket:Ticket) -> Result<(),Error> {
        if ticket != (Ticket { epoch:1, sequence:self.next }) || self.armed.is_none() {
            return Err(Error::UnknownTicket);
        }
        self.armed=None;
        Ok(())
    }

    /// The armed record was admitted under a live lease and already waits in
    /// the local queue, so it still goes out, tagged, when that lease retires
    /// first: another player leaving retires it, and must not end the match
    /// for the player who runs the Copilot. No later record can be armed.
    pub(crate) fn validate_head(&self, record: Option<&CommandRecord>) -> Result<(), Error> {
        let armed = self.armed.as_ref().ok_or(Error::UnknownTicket)?;
        if self.revoked { return Err(Error::Revoked); }
        if record != Some(&armed.record) { return Err(Error::InvalidRecord); }
        Ok(())
    }

    /// Preview without advancing the ticket or ledger. A full reliable FIFO
    /// retries the same packet, with no double admission or sequence advance.
    pub(crate) fn prepare(&self, ordinal: u64, packet: &[u8], mirror: &CommandRecord)
        -> Result<(Vec<u8>, Provenance), Error> {
        let record = single_move(packet)?;
        if native_move(mirror) != native_move(&record) { return Err(Error::InvalidRecord); }
        let frame = u32::try_from(record.frame_stamp()).map_err(|_| Error::InvalidRecord)?;
        let p = Provenance { identity: self.identity, sender: self.sender,
            ticket: Ticket { epoch: 1, sequence: self.next }, frame,
            index: u32::try_from(ordinal).map_err(|_| Error::Capacity)?, record };
        self.validate(self.sender, ordinal, packet, &p)?;
        let mut wire = TAG.to_vec();
        wire.extend(p.encode());
        wire.extend(packet);
        // Single Move + metadata stays far below the native datagram limit.
        if wire.len()>512 { return Err(Error::InvalidRecord); }
        Ok((wire,p))
    }

    fn validate(&self, source: i8, ordinal: u64, packet: &[u8], p: &Provenance) -> Result<(), Error> {
        if self.revoked { return Err(Error::Revoked); }
        if self.observed.len()>=64 { return Err(Error::Capacity); }
        if self.last_tag_frame.is_some_and(|frame| frame>=p.frame) { return Err(Error::CommitOrder); }
        if u64::from(p.index) != ordinal || p.ticket.sequence != self.next {
            return Err(Error::Sequence);
        }
        let native = single_move(packet)?;
        // Ledger validation includes independently authenticated sender, exact
        // retimed decoder bytes and actual source ordinal.
        let mut preview = self.ledger.clone();
        preview.register(source, u32::try_from(native.frame_stamp()).map_err(|_| Error::InvalidRecord)?,
            u32::try_from(ordinal).map_err(|_| Error::Capacity)?, &native, p.clone())
    }

    pub(crate) fn decode<'a>(&self, source: i8, ordinal: u64, bytes: &'a [u8])
        -> Result<(&'a [u8], Provenance), Error> {
        if !is_tag(bytes) || bytes.len()>512 || bytes.len() <= 4 + Provenance::WIRE_LEN { return Err(Error::InvalidRecord); }
        let p = Provenance::decode(&bytes[4..4+Provenance::WIRE_LEN])?;
        let packet = &bytes[4+Provenance::WIRE_LEN..];
        self.validate(source, ordinal, packet, &p)?;
        Ok((packet,p))
    }

    pub(crate) fn commit(&mut self, p: Provenance) -> Result<(), Error> {
        self.ledger.register(self.sender,p.frame,p.index,&p.record,p.clone())?;
        self.next = self.next.checked_add(1).ok_or(Error::Sequence)?;
        let collision = self.last_ordinary_move_frame.is_some_and(|f| f >= p.frame);
        log::debug!(target:"copilot", "tag committed source={} ordinal={} frame={} ticket={:?}", p.sender,p.index,p.frame,p.ticket);
        self.last_tag_frame=Some(p.frame);
        self.observed.push_back(Observed { p, matches:0, applied:false, collision });
        self.armed = None;
        Ok(())
    }

    /// Track potential duplicate/manual/formation ambiguity. Never report
    /// success merely because a byte-identical manual Move was dispatched.
    pub(crate) fn ordinary(&mut self, record: &CommandRecord) {
        if record.house_id() != self.sender || matches!(record.opcode(),
            crate::sim::command_queue::FRAMEINFO_EVENT_OPCODE
            | crate::sim::command::FRAME_SYNC_OPCODE
            | crate::sim::command::TIMING_OPCODE
            | crate::sim::command::PROCESS_TIME_OPCODE) { return; }
        let Ok(frame) = u32::try_from(record.frame_stamp()) else { return; };
        self.last_ordinary_move_frame = Some(self.last_ordinary_move_frame.map_or(frame, |f| f.max(frame)));
        for o in &mut self.observed {
            if frame == o.p.frame { o.collision = true; }
        }
    }

    pub(crate) fn observe(&mut self, frame: u32, record: &CommandRecord, applied: bool) {
        for o in &mut self.observed {
            // Timing changes can retime a DoList after packet admission;
            // v1 does not claim a positive correlation across that change.
            if record.opcode()==crate::sim::command::TIMING_OPCODE && applied {
                o.collision=true;
            }
            if frame == o.p.frame && native_move(record) == native_move(&o.p.record) {
                o.matches = o.matches.saturating_add(1);
                o.applied = applied;
            }
        }
    }

    /// Call only for an actually committed simulation frame, after the
    /// native receiver callbacks. Changed/retimed/missing/ambiguous evidence
    /// remains indeterminate. Replica retirement is frame-ordered, not driven
    /// by the authority's asynchronous Guest acknowledgment.
    pub(crate) fn finish(&mut self, frame: u32) -> Result<Option<NativeReceipt>, Error> {
        if !self.observed.front().is_some_and(|o| o.p.frame <= frame) { return Ok(None); }
        let o = self.observed.pop_front().expect("checked");
        if !o.collision && o.matches == 1 {
            self.ledger.executed(o.p.ticket,o.p.frame,o.p.index,&o.p.record,o.applied)?;
        }
        self.ledger.finish_frame(frame);
        let result = self.ledger.acknowledge(o.p.ticket)?;
        let receipt = NativeReceipt { ticket:o.p.ticket, frame:o.p.frame, source_ordinal:o.p.index, result };
        if self.local == self.sender { self.local_receipt = Some(receipt); }
        log::debug!(target:"copilot", "tag settled {:?} matches={} collision={}",receipt,o.matches,o.collision);
        Ok(Some(receipt))
    }

    pub(crate) fn take_receipt(&mut self) -> Option<NativeReceipt> { self.local_receipt.take() }
    pub(crate) fn revoked(&self) -> bool { self.revoked }

    pub(crate) fn revoke_wire(&self, lease: &AuthorityLease) -> Result<Vec<u8>,Error> {
        if self.local != self.sender || lease.sender() != self.sender { return Err(Error::Authority); }
        if lease.identity() != self.identity { return Err(Error::WrongMatch); }
        if self.revoked || !lease.valid() { return Err(Error::Revoked); }
        if self.armed.is_some() { return Err(Error::Capacity); }
        let mut bytes = REVOKE.to_vec();
        bytes.extend(self.identity);
        bytes.extend(self.next.to_le_bytes());
        Ok(bytes)
    }

    pub(crate) fn receive_revoke(&mut self, source: i8, bytes: &[u8]) -> Result<(),Error> {
        if source != self.sender { return Err(Error::Authority); }
        if bytes.len()!=44 || !is_revoke(bytes) || bytes[4..36]!=self.identity
            || bytes[36..44]!=self.next.to_le_bytes() {
            return Err(Error::InvalidRecord);
        }
        if self.revoked { return Err(Error::Revoked); }
        self.revoked = true;
        self.ledger.revoke();
        Ok(())
    }
}
