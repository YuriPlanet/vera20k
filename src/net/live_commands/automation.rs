// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! What every player of a LAN room accepted before the start: one module, by
//! its SHA-256, for one player. The startup handshake certifies it; the
//! module's orders then travel as that player's ordinary commands.
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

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
        // A build whose Copilot sent tagged packets must not certify this room.
        out.extend(b"VAT2");
        out.extend(self.room_nonce);
        out.extend(self.room_revision.to_le_bytes());
        out.extend([self.authority_row, self.sender as u8]);
        out.extend(self.guest_sha256);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationError {
    Disabled, Unreleased, Authority, Revoked, GuestMismatch,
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
    pub(super) fn issue(&mut self, policy: AutomationPolicy,
        local: i8, guest: &[u8]) -> Result<AuthorityLease, AutomationError> {
        if !self.active() { return Err(AutomationError::Revoked); }
        if local != policy.sender { return Err(AutomationError::Authority); }
        if self.issued { return Err(AutomationError::Revoked); }
        if crate::util::sha256::sha256_bytes(guest) != policy.guest_sha256 {
            return Err(AutomationError::GuestMismatch);
        }
        self.issued = true;
        Ok(AuthorityLease { active: Arc::clone(&self.active), sender: local })
    }
}
impl Drop for LeaseOwner {
    fn drop(&mut self) { self.revoke(); }
}

/// A non-cloneable local proof, not a wire credential or simulation field.
/// The live session owns revocation; dropping it invalidates this proof.
pub struct AuthorityLease {
    active: Arc<AtomicBool>,
    sender: i8,
}
impl AuthorityLease {
    pub fn valid(&self) -> bool { self.active.load(Ordering::Acquire) }
    pub fn sender(&self) -> i8 { self.sender }
}
impl Drop for AuthorityLease {
    fn drop(&mut self) { self.active.store(false, Ordering::Release); }
}
