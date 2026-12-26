//! VERA startup certificate over one immutable install-time admission.
//! Native Receive64A0C0 marks first FRAMESYNC64A3C9 and checks only the seed
//! 64A5DD..5E8; Wait_For_Players648710 tallies against a changing node count649148..1F7.
//! UDP/relay adaptation: certify the same frozen active set, canonical
//! initial state, build and rules before allowing that native barrier to
//! release. Source: original gamemd.exe instructions. This is not a native
//! consensus protocol.

use crate::net::reliable::Delivery;
use std::num::NonZeroU32;
use super::automation::{AutomationPolicy, CommittedLedger};

const MAGIC: &[u8; 4] = b"VSA1";
const HELLO: u8 = 1;
const READY: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartupError {
    #[error("invalid original or active multiplayer admission")]
    InvalidAdmission,
    #[error("initial active roster is not a majority of the original admission")]
    NoMajority,
    #[error("startup control does not match this immutable admission")]
    Mismatch,
    #[error("startup lost a required participant before agreement")]
    Aborted,
    /// VERA: the lobby's certificate names more or fewer players than the
    /// match admitted ([`super::relay_clock`]).
    #[error("the lobby's match clock names a different number of players than this match")]
    ClockRoster,
}

/// The install-time admission every peer certifies before the start.
/// Pairs bind shared raw setup row to constructed House. LAN source vectors
/// are local-first, so their ordinal or socket address must never be hashed.
/// Active rows are fixed at install after the native loading wait.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StartupAgreement {
    houses: Vec<(u8, i8)>,
    active: u32,
    seed: u32,
    max_ahead: i32,
    fps: u16,
    send_rate: u8,
    world_hash: u64,
    /// VERA: digests of the build and the rules this game plays (the app's
    /// `shell_network_setup::agreement`). The same initial world played by
    /// another build or other rules desyncs later, so it never starts.
    build: u64,
    rules: u64,
    /// VERA: what this game's simulation took from the contents of its
    /// picture and model files (the app passes `RuleSet::file_inputs_hash`),
    /// which no room compares. Games whose files would make their battles
    /// differ never start.
    files: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    automation: Option<AutomationPolicy>,
}

impl StartupAgreement {
    pub fn new(
        houses: impl IntoIterator<Item = (u8, i8)>,
        active_rows: impl IntoIterator<Item = u8>,
        seed: u32,
        max_ahead: i32,
        fps: u16,
        frame_send_rate: NonZeroU32,
        world_hash: u64,
        file_inputs: u64,
        version: &str,
        rules_digest: &str,
    ) -> Result<Self, StartupError> {
        let mut houses: Vec<_> = houses.into_iter().collect();
        houses.sort_unstable_by_key(|&(row, _)| row);
        let mut seen_houses = 0u32;
        let mut original = 0u32;
        if houses.is_empty()
            || houses.len() > crate::NETWORK_PLAYER_SLOT_COUNT
            || max_ahead < 0
            || fps == 0
            || frame_send_rate.get() > u32::from(u8::MAX)
        {
            return Err(StartupError::InvalidAdmission);
        }
        for &(row, house) in &houses {
            if usize::from(row) >= crate::NETWORK_PLAYER_SLOT_COUNT
                || original & (1u32 << row) != 0
                || !(0..32).contains(&house)
                || seen_houses & (1u32 << house) != 0
            {
                return Err(StartupError::InvalidAdmission);
            }
            original |= 1u32 << row;
            seen_houses |= 1u32 << house;
        }
        let mut active = 0u32;
        for row in active_rows {
            if row >= 32 || original & (1u32 << row) == 0 || active & (1u32 << row) != 0 {
                return Err(StartupError::InvalidAdmission);
            }
            active |= 1u32 << row;
        }
        // A full original one-human LAN game (with AI) remains native. Strict
        // original majorities intersect, so two different survivor sets cannot
        // both certify: an ordinary VERA identity emits only its one immutable
        // proposal in this fresh scope. This is not Byzantine consensus. A
        // narrowed singleton/minority may never elect itself into a match.
        let count = active.count_ones() as usize;
        if count * 2 <= houses.len() || (houses.len() > 1 && count < 2) {
            return Err(StartupError::NoMajority);
        }
        Ok(Self {
            houses,
            active,
            seed,
            max_ahead,
            fps,
            send_rate: frame_send_rate.get() as u8,
            world_hash,
            build: build_part(version),
            rules: rules_part(rules_digest),
            files: file_inputs,
            automation: None,
        })
    }

    /// Explicit identical opt-in by all original participants. The existing
    /// startup HELLO/READY bytes certify this policy, not a unilateral host
    /// flag. A reduced loading roster may not enable automation.
    pub fn with_automation(mut self, policy: AutomationPolicy) -> Result<Self, StartupError> {
        if !policy.valid() || self.houses.len() < 2
            || self.active.count_ones() as usize != self.houses.len()
            || self.row_for_house(policy.sender) != Some(policy.authority_row) {
            return Err(StartupError::InvalidAdmission);
        }
        self.automation = Some(policy);
        Ok(self)
    }

    pub fn automation(&self) -> Option<AutomationPolicy> { self.automation }

    pub(super) fn automation_identity(&self) -> [u8; 32] {
        crate::util::sha256::sha256_bytes(&self.identity())
    }

    pub(super) fn original_houses(&self) -> usize {
        self.houses.len()
    }

    /// The relay clock requires the entire originally certified membership.
    /// A loading-survivor majority cannot start a different timeline.
    pub(super) fn sequencing_identity(&self) -> Result<([u8; 32], u16, usize), StartupError> {
        if self
            .houses
            .iter()
            .any(|(row, _)| self.active & (1 << row) == 0)
        {
            return Err(StartupError::InvalidAdmission);
        }
        Ok((
            crate::util::sha256::sha256_bytes(&self.identity()),
            self.fps,
            self.houses.len(),
        ))
    }

    /// Each part of this client's start identity, for the report of a match
    /// that never started: two clients' reports show which part differs.
    pub fn report_parts(&self) -> [(&'static str, u64); 10] {
        let mut houses = Vec::with_capacity(2 * self.houses.len());
        for &(row, house) in &self.houses {
            houses.extend([row, house as u8]);
        }
        [
            ("setup_houses", digest64(&houses)),
            ("setup_active", u64::from(self.active)),
            ("setup_seed", u64::from(self.seed)),
            ("setup_max_ahead", self.max_ahead as u64),
            ("setup_fps", u64::from(self.fps)),
            ("setup_send_rate", u64::from(self.send_rate)),
            ("world", self.world_hash),
            ("build", self.build),
            ("rules", self.rules),
            ("asset_files", self.files),
        ]
    }

    fn row_for_house(&self, house: i8) -> Option<u8> {
        self.houses
            .iter()
            .find(|&&(_, candidate)| candidate == house)
            .map(|&(row, _)| row)
            .filter(|&row| self.active & (1u32 << row) != 0)
    }

    fn identity(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(48 + 2 * self.houses.len());
        bytes.push(self.houses.len() as u8);
        for &(row, house) in &self.houses {
            bytes.extend([row, house as u8]);
        }
        bytes.extend(self.active.to_le_bytes());
        bytes.extend(self.seed.to_le_bytes());
        bytes.extend(self.max_ahead.to_le_bytes());
        bytes.extend(self.fps.to_le_bytes());
        bytes.push(self.send_rate);
        bytes.extend(self.world_hash.to_le_bytes());
        bytes.extend(self.build.to_le_bytes());
        bytes.extend(self.rules.to_le_bytes());
        bytes.extend(self.files.to_le_bytes());
        if let Some(policy) = self.automation { policy.append_identity(&mut bytes); }
        bytes
    }
}

/// The start's `build` part for the multiplayer `version`
/// (`app::network_build_version`). A launcher's start probe reports it too
/// (`app::start_probe`), so a room compares what the start certifies.
pub fn build_part(version: &str) -> u64 {
    digest64(version.as_bytes())
}

/// The start's `rules` part for the rules a match plays
/// (`shell_network_setup::agreement::start_rules`), as [`build_part`].
pub fn rules_part(rules_digest: &str) -> u64 {
    digest64(rules_digest.as_bytes())
}

/// A start part as the lobby reads it (`start_hash` in
/// docs/en/lobby-protocol.md, a start probe's report): 16 hex digits.
pub fn part_hex(part: u64) -> String {
    format!("{part:016x}")
}

fn digest64(bytes: &[u8]) -> u64 {
    let digest = crate::util::sha256::sha256_bytes(bytes);
    u64::from_le_bytes(crate::util::read_helpers::array_at::<0, 8, _>(&digest))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Pending,
    Released,
    Failed,
}

/// Sole handshake state, retained by the existing LiveCommandSession. The
/// reliability owner retains every queued control until its own ACK retires it;
/// these flags mean queue admission, never delivery or a second retry queue.
#[derive(Debug)]
pub(super) struct StartupHandshake {
    agreement: StartupAgreement,
    local_row: u8,
    hello_sent: bool,
    ready_sent: bool,
    hello: u32,
    ready: u32,
    phase: Phase,
}

impl StartupHandshake {
    pub(super) fn new(
        agreement: StartupAgreement,
        local_house: i8,
        peers: impl IntoIterator<Item = i8>,
        seed: u32,
        rate: NonZeroU32,
    ) -> Result<Self, StartupError> {
        let local_row = agreement
            .row_for_house(local_house)
            .ok_or(StartupError::InvalidAdmission)?;
        let mut connected = 1u32 << local_row;
        for house in peers {
            let source = agreement
                .row_for_house(house)
                .ok_or(StartupError::InvalidAdmission)?;
            if connected & (1u32 << source) != 0 {
                return Err(StartupError::InvalidAdmission);
            }
            connected |= 1u32 << source;
        }
        if connected != agreement.active
            || agreement.seed != seed
            || u32::from(agreement.send_rate) != rate.get()
        {
            return Err(StartupError::InvalidAdmission);
        }
        Ok(Self {
            agreement,
            local_row,
            hello_sent: false,
            ready_sent: false,
            hello: 1u32 << local_row,
            ready: 1u32 << local_row,
            phase: Phase::Pending,
        })
    }

    pub(super) fn automation(&self) -> Option<AutomationPolicy> { self.agreement.automation() }
    pub(super) fn automation_identity(&self) -> [u8; 32] { self.agreement.automation_identity() }
    pub(super) fn automation_ledger(&self) -> Option<CommittedLedger> {
        if !self.released() { return None; }
        self.automation().map(|policy| CommittedLedger::new(self.automation_identity(), policy))
    }

    pub(super) fn pending(&self) -> bool {
        self.phase == Phase::Pending
    }
    pub(super) fn failed(&self) -> bool {
        self.phase == Phase::Failed
    }
    pub(super) fn released(&self) -> bool {
        self.phase == Phase::Released
    }
    pub(super) fn abort(&mut self) {
        if self.pending() {
            self.phase = Phase::Failed;
        }
    }

    pub(super) fn flush(&mut self, mut send: impl FnMut(&[u8]) -> bool) {
        if !self.pending() {
            return;
        }
        if !self.hello_sent {
            let bytes = self.control(HELLO);
            if !send(&bytes) {
                return;
            }
            self.hello_sent = true;
        }
        if self.hello == self.agreement.active && !self.ready_sent {
            let bytes = self.control(READY);
            if send(&bytes) {
                self.ready_sent = true;
            }
        }
    }

    pub(super) fn control(&self, kind: u8) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(46 + 2 * self.agreement.houses.len());
        bytes.extend(MAGIC);
        bytes.push(kind);
        bytes.push(self.local_row);
        bytes.extend(self.agreement.identity());
        bytes
    }

    pub(super) fn receive(
        &mut self,
        house: i8,
        payload: &[u8],
        delivery: Delivery,
    ) -> Result<bool, StartupError> {
        if !payload.starts_with(MAGIC) {
            return Ok(false);
        }
        if self.failed() {
            return Err(StartupError::Aborted);
        }
        let source = self
            .agreement
            .row_for_house(house)
            .ok_or(StartupError::Mismatch)?;
        if delivery != Delivery::Reliable
            || payload.get(5) != Some(&source)
            || payload.get(6..) != Some(self.agreement.identity().as_slice())
        {
            self.phase = Phase::Failed;
            return Err(StartupError::Mismatch);
        }
        match payload.get(4).copied() {
            Some(HELLO) => self.hello |= 1u32 << source,
            Some(READY) if self.hello & (1u32 << source) != 0 => self.ready |= 1u32 << source,
            _ => {
                self.phase = Phase::Failed;
                return Err(StartupError::Mismatch);
            }
        }
        Ok(true)
    }

    pub(super) fn complete(&self) -> bool {
        self.phase == Phase::Released
            || (self.pending()
                && self.hello_sent
                && self.ready_sent
                && self.hello == self.agreement.active
                && self.ready == self.agreement.active)
    }

    pub(super) fn release(&mut self) {
        assert!(
            self.complete(),
            "only a complete frozen admission may release startup"
        );
        self.phase = Phase::Released;
    }
}
