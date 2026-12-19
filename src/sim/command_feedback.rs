//! Transient native command evidence. Not saved, hashed, replayed or used to
//! admit commands. The native queue and native lifecycle remain authoritative.
use std::collections::{BTreeMap, VecDeque};
use crate::sim::{command::Command, intern::InternedId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AttemptId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    pub id: AttemptId,
    pub owner: InternedId,
    pub issued_at: u64,
    pub authority: u64,
}

#[derive(Debug, Clone)]
pub struct Admission {
    pub attempt: Attempt,
    pub command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStatus {
    Applied,
    Refused,
}

#[derive(Debug, Clone)]
pub struct Execution {
    pub attempt: Attempt,
    pub tick: u64,
    pub command: Command,
    pub status: ExecutionStatus,
    /// The exact native product, if its identity was observed across dispatch.
    /// No identity is inferred from type, coordinates or a new unrelated actor.
    pub product: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversionKind { Deploy, Undeploy }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conversion {
    pub attempt: Attempt,
    pub tick: u64,
    pub source: u64,
    pub result: u64,
    pub kind: ConversionKind,
}

const MAX_RECEIPTS: usize = 2048;
const MAX_CONVERSIONS: usize = 256;
const CONVERSION_WINDOW: u64 = 900;

#[derive(Debug, Clone, Default)]
pub(crate) struct Feedback {
    next: u64,
    executions: BTreeMap<InternedId, VecDeque<Execution>>,
    converting: BTreeMap<u64, (Attempt, ConversionKind)>,
    conversions: VecDeque<Conversion>,
}

impl Feedback {
    pub(crate) fn allocate(&mut self, owner: InternedId, tick: u64, authority: u64) -> Attempt {
        self.next = self.next.checked_add(1).expect("native attempt id exhausted");
        Attempt { id: AttemptId(self.next), owner, issued_at: tick, authority }
    }

    /// An intervening player/native dispatch supersedes the pending attribution.
    /// It never cancels the real action, only the proof owned by this observer.
    pub(crate) fn before_dispatch(&mut self, command: &Command, tag: Option<Attempt>, now: u64) {
        if self.converting.is_empty() && tag.is_none() { return; }
        // Amortize age cleanup; conversion is also checked on lookup.
        if now % 150 == 0 {
            self.converting.retain(|_, (a, _)| now.saturating_sub(a.issued_at) < CONVERSION_WINDOW);
        }
        let conversion = match command {
            Command::DeployMcv { entity_id } => Some((*entity_id, ConversionKind::Deploy)),
            Command::UndeployBuilding { entity_id } => Some((*entity_id, ConversionKind::Undeploy)),
            _ => None,
        };
        if let Some((actor, kind)) = conversion {
            self.converting.remove(&actor);
            if let Some(attempt) = tag {
                if self.converting.len() >= MAX_CONVERSIONS {
                    // Evict the oldest attribution deterministically, never
                    // claim a later unrelated conversion.
                    if let Some(old)=self.converting.iter().min_by_key(|(_, (a,_))|a.id).map(|(id,_)|*id) {
                        self.converting.remove(&old);
                    }
                }
                self.converting.insert(actor, (attempt, kind));
            }
        } else {
            let actor = match command {
                Command::SellBuilding { entity_id } | Command::Stop { entity_id }
                | Command::Move { entity_id, .. } | Command::Guard { entity_id, .. }
                | Command::MoveToObject { entity_id, .. } | Command::Scatter { entity_id } => Some(*entity_id),
                other => other.megamission_actor(),
            };
            if let Some(actor) = actor { self.converting.remove(&actor); }
        }
    }

    pub(crate) fn record_execution(&mut self, receipt: Execution) {
        if receipt.status == ExecutionStatus::Refused {
            self.converting.retain(|_, (a, _)| a.id != receipt.attempt.id);
        }
        let rows = self.executions.entry(receipt.attempt.owner).or_default();
        if rows.len() == MAX_RECEIPTS { rows.pop_front(); }
        rows.push_back(receipt);
    }

    pub(crate) fn drain(&mut self, owner: InternedId) -> Vec<Execution> {
        self.executions.remove(&owner).map_or_else(Vec::new, |rows| rows.into_iter().collect())
    }

    pub(crate) fn conversion(&mut self, owner: InternedId, source: u64, result: u64,
                              kind: ConversionKind, tick: u64) {
        let Some((attempt, expected)) = self.converting.remove(&source) else { return; };
        if attempt.owner != owner || expected != kind
            || tick.saturating_sub(attempt.issued_at) >= CONVERSION_WINDOW { return; }
        if self.conversions.len() == MAX_CONVERSIONS { self.conversions.pop_front(); }
        self.conversions.push_back(Conversion { attempt, tick, source, result, kind });
    }

    pub(crate) fn find_conversion(&self, owner: InternedId, id: AttemptId, source: u64,
                                  kind: ConversionKind, now: u64) -> Option<Conversion> {
        self.conversions.iter().rev().find(|c| c.attempt.owner == owner && c.attempt.id == id
            && c.source == source && c.kind == kind && c.tick <= now
            && now.saturating_sub(c.tick) < CONVERSION_WINDOW).copied()
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    #[test]
    fn ap022_conversion_is_bound_to_exact_attempt_owner_and_native_source() {
        let mut f = Feedback::default();
        let house = InternedId::from_index(1);
        let other = InternedId::from_index(2);
        let a = f.allocate(house, 10, 1);
        let b = f.allocate(house, 10, 1);
        f.before_dispatch(&Command::DeployMcv { entity_id: 7 }, Some(a), 10);
        f.before_dispatch(&Command::DeployMcv { entity_id: 8 }, Some(b), 10);
        f.conversion(house, 7, 100, ConversionKind::Deploy, 11);
        assert_eq!(f.find_conversion(house, a.id, 7, ConversionKind::Deploy, 12).unwrap().result, 100);
        assert!(f.find_conversion(house, b.id, 7, ConversionKind::Deploy, 12).is_none());
        assert!(f.find_conversion(other, a.id, 7, ConversionKind::Deploy, 12).is_none());
        // A manual stop cannot be attributed to an older accepted deploy.
        f.before_dispatch(&Command::Stop { entity_id: 8 }, None, 11);
        f.conversion(house, 8, 101, ConversionKind::Deploy, 12);
        assert!(f.find_conversion(house, b.id, 8, ConversionKind::Deploy, 13).is_none());
    }
}
