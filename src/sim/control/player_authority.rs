//! AP018: explicit session reservations and short input-priority leases.
//! No command creation, wall clock, native cancellation, or control-group write.
use std::collections::{BTreeMap, BTreeSet};

use crate::sim::command::{Command, MegaMissionRecord, PaidSuperRecord, PlaceRecord,
    ProductionRecord, SpecialPlaceRecord};
use crate::sim::control::board::{AutoPlayDomains, actor_of, belongs_to_abilities,
    belongs_to_production};

const ACTOR_GRACE: u64 = 90;
const HOUSE_GRACE: u64 = 15;

#[derive(Default)]
pub(crate) struct PlayerAuthority {
    reserved: BTreeSet<u64>,
    lease_until: BTreeMap<u64, u64>,
    active: BTreeSet<u64>,
    // Exclusive end ticks: production, forces, abilities.
    until: [u64; 3],
    tick: u64,
}

impl PlayerAuthority {
    pub(crate) fn active(&self) -> &BTreeSet<u64> { &self.active }
    pub(crate) fn reserved_count(&self) -> usize { self.reserved.len() }
    pub(crate) fn lease_count(&self) -> usize { self.lease_until.len() }

    pub(crate) fn refresh(&mut self, tick: u64, mut live_owned: impl FnMut(u64) -> bool) {
        self.tick = tick;
        self.reserved.retain(|id| live_owned(*id));
        self.lease_until.retain(|id, until| *until > tick && live_owned(*id));
        self.rebuild_active();
    }

    fn rebuild_active(&mut self) {
        self.active.clear();
        self.active.extend(self.reserved.iter().copied());
        self.active.extend(self.lease_until.keys().copied());
    }

    /// A mixed selection always becomes reserved; only an entirely reserved
    /// selection is handed back. Explicit release also clears its short lease.
    pub(crate) fn toggle(&mut self, selected: &BTreeSet<u64>) -> Option<(bool, usize)> {
        if selected.is_empty() { return None; }
        let reserve = !selected.iter().all(|id| self.reserved.contains(id));
        for &id in selected {
            if reserve { self.reserved.insert(id); }
            else { self.reserved.remove(&id); self.lease_until.remove(&id); }
        }
        self.rebuild_active();
        Some((reserve, selected.len()))
    }

    pub(crate) fn effective(&self, requested: AutoPlayDomains) -> AutoPlayDomains {
        AutoPlayDomains {
            production: requested.production && self.tick >= self.until[0],
            forces: requested.forces && self.tick >= self.until[1],
            abilities: requested.abilities && self.tick >= self.until[2],
            grouped_only: requested.grouped_only,
        }
    }

    fn actor(&mut self, id: u64) {
        let end = self.tick.saturating_add(ACTOR_GRACE);
        let old = self.lease_until.entry(id).or_default();
        *old = (*old).max(end);
    }
    fn domain(&mut self, slot: usize, ticks: u64) {
        self.until[slot] = self.until[slot].max(self.tick.saturating_add(ticks));
    }

    /// These are already admitted own-house pending inputs, not asserted to
    /// originate from a human. Offline GUI input is prioritized conservatively.
    /// The caller never interprets the inert outer owner of a raw carrier.
    pub(crate) fn observe_pending(&mut self, command: &Command) {
        match command {
            Command::Select { .. } | Command::AssignControlGroup { .. }
            | Command::MoveFlash { .. } | Command::SetGameSpeed { .. }
            | Command::LiveGameSpeed { .. } | Command::SetLatencyFudge { .. }
            | Command::OpenOptions => return,
            Command::SetRally { producer_ids, .. } => {
                for &id in producer_ids { self.actor(id); }
                self.domain(0, HOUSE_GRACE);
            }
            Command::SynchronizedRecord { record } => {
                if ProductionRecord::decode(record).is_some() || PlaceRecord::decode(record).is_some() {
                    self.domain(0, HOUSE_GRACE);
                } else if SpecialPlaceRecord::decode(record).is_some() || PaidSuperRecord::decode(record).is_some() {
                    self.domain(2, HOUSE_GRACE);
                } else if let Some(mission) = MegaMissionRecord::decode(record) {
                    if let Ok(id) = u64::try_from(mission.source_id) { self.actor(id); }
                    else { self.domain(1, 1); }
                } else {
                    // Unknown raw operation: yield this boundary only. Do not
                    // fabricate its actor, infer a lasting reservation, or decode
                    // a custom grant from diagnostic envelope metadata.
                    for slot in 0..3 { self.domain(slot, 1); }
                }
            }
            Command::PlanningRecord { .. } => self.domain(1, 1),
            Command::ExitMatch | Command::Destruct | Command::RemovePlayer { .. } => {
                for slot in 0..3 { self.domain(slot, 1); }
            }
            _ => {
                if let Some(actor) = actor_of(command) { self.actor(actor); }
                if belongs_to_production(command) { self.domain(0, HOUSE_GRACE); }
                else if belongs_to_abilities(command) { self.domain(2, HOUSE_GRACE); }
                else if actor_of(command).is_none() { self.domain(1, 1); }
            }
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::sim::intern::InternedId;

    #[test]
    fn ap018_explicit_reservation_survives_scope_changes_and_only_explicit_release() {
        let mut a = PlayerAuthority::default();
        assert_eq!(a.toggle(&BTreeSet::from([7])), Some((true, 1)));
        assert_eq!(a.toggle(&BTreeSet::from([7, 8])), Some((true, 2)));
        a.refresh(10000, |_| true);
        assert_eq!(a.active(), &BTreeSet::from([7, 8]));
        for grouped_only in [false, true] {
            let d = AutoPlayDomains { grouped_only, ..AutoPlayDomains::NONE };
            assert_eq!(a.effective(d), d);
            assert!(a.active().contains(&7));
        }
        assert_eq!(a.toggle(&BTreeSet::from([7])), Some((false, 1)));
        assert_eq!(a.active(), &BTreeSet::from([8]));
        a.refresh(10001, |_| false);
        assert!(a.active().is_empty());
    }

    #[test]
    fn ap018_input_grace_is_bounded_and_independent_of_requested_switches() {
        let mut a = PlayerAuthority::default();
        a.refresh(10, |_| true);
        a.observe_pending(&Command::Stop { entity_id: 7 });
        a.observe_pending(&Command::QueueProduction { type_id: InternedId::from_index(1) });
        a.observe_pending(&Command::Select { entity_ids: vec![8], additive: false });
        a.refresh(10, |_| true);
        assert_eq!(a.active(), &BTreeSet::from([7]));
        let requested = AutoPlayDomains::ALL;
        assert!(!a.effective(requested).production);
        assert!(a.effective(requested).forces && a.effective(requested).abilities);
        a.refresh(25, |_| true);
        assert_eq!(a.effective(requested), requested);
        a.refresh(99, |_| true);
        assert!(a.active().contains(&7));
        a.refresh(100, |_| true);
        assert!(a.active().is_empty());
        assert_eq!(a.effective(AutoPlayDomains::NONE), AutoPlayDomains::NONE);
    }

    #[test]
    fn ap018_manual_release_does_not_wait_for_an_expired_lease() {
        let mut a = PlayerAuthority::default();
        a.refresh(10, |_| true);
        a.observe_pending(&Command::Stop { entity_id: 7 });
        a.refresh(10, |_| true);
        assert_eq!(a.toggle(&BTreeSet::from([7])), Some((true, 1)));
        assert_eq!(a.toggle(&BTreeSet::from([7])), Some((false, 1)));
        assert!(a.active().is_empty());
        assert_eq!(a.lease_count(), 0);
    }
}
