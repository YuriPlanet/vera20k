//! Closed native Cargo/Rider leaf publications. Pending radio, gunner,
//! placement, Limbo, damage, UnInit and recursive callbacks remain ordered.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{EntityStore, RegionKey, RegionalAddress};
use crate::sim::cell_map::RegionalBatchReport;
use crate::sim::components::Position;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::passenger_state::PassengerRole;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegionalPassengerEvidence {
    pub attaches: u64,
    pub follows: u64,
    pub inverse_rows: u64,
    pub position_rows: u64,
    pub cross_owner_rows: u64,
    pub max_regions: usize,
    pub max_threads: usize,
    pub overlap_batches: u64,
}

#[derive(Clone, Copy)]
enum RiderWrite {
    Attach(u64),
    Follow(Position),
}

impl EntityStore {
    pub fn regional_passenger_evidence(&self) -> RegionalPassengerEvidence {
        self.cols.regional_passengers
    }

    /// Narrow synchronous raw Cargo leaf; no caller receives a whole
    /// foreign entity or a grant to perform radio/lifecycle callbacks.
    pub fn regional_passenger_role_mut(
        &mut self, address: RegionalAddress, owner: RegionKey,
    ) -> Option<&mut PassengerRole> {
        if address.region() != owner || !self.regional_address_current(address) {
            return None;
        }
        self.get_mut(address.actor()).map(GameEntity::passenger_role_mut)
    }

    /// Complete, unique physical cold-row workset. Missing members, carrier
    /// aliases, duplicate grants and retired epochs use the original lane.
    fn regional_rider_rows(
        &self, carrier: RegionalAddress, riders: &[RegionalAddress],
    ) -> Option<BTreeMap<RegionKey, Vec<usize>>> {
        self.cols.regional_storage?;
        if !self.regional_address_current(carrier) || self.get(carrier.actor()).is_none()
            || riders.is_empty() { return None; }
        let carrier_slot = self.slot_of(carrier.actor())?.index();
        if self.cols.entities.regional_location(carrier_slot)?.0 != carrier.region() {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut by_region = BTreeMap::<RegionKey, Vec<usize>>::new();
        for &address in riders {
            if address.actor() == carrier.actor() || !seen.insert(address.actor())
                || !self.regional_address_current(address) { return None; }
            let slot = self.slot_of(address.actor())?.index();
            let (region, local) = self.cols.entities.regional_location(slot)?;
            if region != address.region() || self.cols.entities.get(slot)?.is_none() {
                return None;
            }
            by_region.entry(region).or_default().push(local);
        }
        Some(by_region)
    }

    /// Publish the known independent rows without walking every actor in
    /// a region. Journals match each native get_mut in Cargo head order,
    /// including the expiry hand-out and wake for an unchanged rider.
    fn publish_rider_rows(
        &mut self, riders: &[RegionalAddress], mut by_region: BTreeMap<RegionKey, Vec<usize>>,
        write: RiderWrite,
    ) -> RegionalBatchReport {
        let parallel = self.cols.regional_storage.expect("preflighted storage").parallel;
        for address in riders {
            let slot = self.slot_of(address.actor()).expect("preflighted rider").index();
            self.prepare_actor_edit(address.actor(), slot);
        }
        let buckets = self.cols.entities.buckets_mut().expect("regional cold rows");
        let run = |(region, actors, rows): &mut (RegionKey, &mut Vec<Option<GameEntity>>, Vec<usize>)| {
            let start = std::time::Instant::now();
            let thread = std::thread::current().id();
            for &local in rows.iter() {
                let entity = actors[local].as_mut().expect("preflighted rider row");
                match write {
                    RiderWrite::Attach(carrier) => {
                        // Native add_cargo_members leaves an already-boarded
                        // rider's independent Transporter and open-top flag.
                        if entity.passenger_role().inside_transport_id() != Some(carrier) {
                            entity.passenger_role_mut().set_inside_transport(carrier, false);
                        }
                    }
                    RiderWrite::Follow(position) => entity.position.copy_from(position),
                }
            }
            (*region, thread, start, std::time::Instant::now())
        };
        // Most transports occupy a single physical region. Do not scan
        // unrelated buckets for these small, frequent SetLocation tails.
        let mut work = Vec::with_capacity(by_region.len());
        if by_region.len() == 1 {
            let (region, rows) = by_region.pop_first().expect("nonempty rider regions");
            let bucket = buckets.get_mut(&region).expect("preflighted bucket");
            work.push((region, &mut bucket.values, rows));
        } else {
            for (&region, bucket) in buckets.iter_mut() {
                if let Some(rows) = by_region.remove(&region) {
                    work.push((region, &mut bucket.values, rows));
                }
            }
        }
        assert!(by_region.is_empty());
        let (done, dispatch) = self.cols.regional_cohorts.dispatch(work, parallel, |job| Some(job.0), run);
        self.cols.regional_cohorts.record_physical_dispatch(dispatch);
        let threads = done.iter().map(|x| x.1).collect::<HashSet<_>>().len();
        let overlap = done.iter().enumerate().any(|(i, a)| done[i+1..].iter().any(|b|
            a.0 != b.0 && a.1 != b.1 && a.2 < b.3 && b.2 < a.3));
        RegionalBatchReport { writes: riders.len(), regions: done.len(), threads, overlap }
    }

    fn record_riders(&mut self, carrier: RegionalAddress, riders: &[RegionalAddress],
        attach: bool, report: RegionalBatchReport) {
        let s = &mut self.cols.regional_passengers;
        if attach {
            s.attaches += 1;
            s.inverse_rows += report.writes as u64;
        } else {
            s.follows += 1;
            s.position_rows += report.writes as u64;
        }
        s.cross_owner_rows += riders.iter().filter(|r| r.region() != carrier.region()).count() as u64;
        s.max_regions = s.max_regions.max(report.regions);
        s.max_threads = s.max_threads.max(report.threads);
        s.overlap_batches += u64::from(report.overlap);
    }

    /// Only the admitted native CargoClass attach leaf, AFTER the caller's
    /// Limbo/radio policy. Prepend/recount on the carrier first, then publish
    /// independent inverse member rows. No callback sees an intermediate
    /// state. Ordinary missing/duplicate member semantics are not changed.
    pub fn publish_regional_cargo_attach(
        &mut self, carrier: RegionalAddress, members: &[(RegionalAddress, f64)],
    ) -> bool {
        let riders: Vec<_> = members.iter().map(|x| x.0).collect();
        let Some(rows) = self.regional_rider_rows(carrier, &riders) else { return false; };
        let chain: Vec<_> = members.iter().map(|&(a, size)| (a.actor(), size)).collect();
        self.regional_passenger_role_mut(carrier, carrier.region())
            .expect("preflighted carrier").ensure_hold().board_forced_chain(&chain);
        let report = self.publish_rider_rows(&riders, rows, RiderWrite::Attach(carrier.actor()));
        self.record_riders(carrier, &riders, true, report);
        true
    }

    /// Original SetLocation tail only. Read the current actual cargo head
    /// sequence and carrier coordinate; a changed chain or stale address
    /// refuses before *any* journal. No occupancy or recursive rider move.
    pub fn publish_regional_rider_follow(
        &mut self, carrier: RegionalAddress, riders: &[RegionalAddress],
    ) -> bool {
        let Some(rows) = self.regional_rider_rows(carrier, riders) else { return false; };
        let actor = self.get(carrier.actor()).expect("preflighted carrier");
        if !actor.passenger_role().cargo().is_some_and(|cargo|
            cargo.passengers().iter().copied().eq(riders.iter().map(|a| a.actor()))) {
            return false;
        }
        let position = actor.position;
        let report = self.publish_rider_rows(riders, rows, RiderWrite::Follow(position));
        self.record_riders(carrier, riders, false, report);
        true
    }
}
