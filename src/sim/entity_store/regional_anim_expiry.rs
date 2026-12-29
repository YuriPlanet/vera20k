//! Dedicated Anim expiry only: unlike generic pointer expiry, these
//! receivers mutate only the holder's own exact Anim references.
//! AlphaShape and Bullet receivers remain on the ordered coordinator.
use super::{EntityStore, RegionalAddress, RegionalWriteEvidence, RegionKey};
use crate::sim::cell_map::RegionalBatchReport;
use crate::sim::game_entity_state::GameEntity;
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn techno_anim_expired(entity: &mut GameEntity, expired: u64) {
    entity.parachute_animation_expired(expired);
    entity.emp_anim_pointer_expired(expired);
    if entity.attached_effect_anims().any(|anim| anim == expired) {
        entity.attached_effect_anim_expired(expired);
    }
}

fn parasite_anim_expired(entity: &mut GameEntity, expired: u64) {
    // PointerExpired62A484..62A490: the dedicated local Parasite receiver.
    if let Some(state) = entity.parasite_class_mut() {
        state.grapple_mut().expire_anim(expired);
    }
}

impl EntityStore {
    /// Preserve both native hand-outs, including unchanged stale-index holders.
    pub fn expire_held_anim_for(&mut self, holder: u64, expired: u64) {
        if let Some(entity) = self.get_mut(holder) {
            techno_anim_expired(entity, expired);
        }
        if let Some(entity) = self.get_mut(holder) {
            parasite_anim_expired(entity, expired);
        }
    }

    pub fn regional_anim_expiry_evidence(&self) -> RegionalWriteEvidence {
        self.cols.regional_anim_expiry
    }

    /// Complete, unique, live holder set obtained by the caller's dedicated
    /// index visit. This is not an admission path for generic pointer expiry.
    /// A stale address or duplicate refuses before the first native hand-out.
    pub fn publish_regional_anim_expiry(
        &mut self, holders: &[RegionalAddress], expired: u64,
    ) -> Option<RegionalBatchReport> {
        let parallel = self.cols.regional_storage?.parallel;
        if holders.is_empty() { return Some(RegionalBatchReport::default()); }
        let mut seen = BTreeSet::new();
        let mut rows = BTreeMap::<RegionKey, Vec<usize>>::new();
        for &address in holders {
            if !seen.insert(address.actor()) || !self.regional_address_current(address) {
                return None;
            }
            let slot = self.slot_of(address.actor())?.index();
            let (owner, local) = self.cols.entities.regional_location(slot)?;
            if owner != address.region() || self.cols.entities.get(slot)?.is_none() {
                return None;
            }
            rows.entry(owner).or_default().push(local);
        }
        // Exactly two journal/wake operations per native index recipient,
        // in its original ascending visit order. No observers run between
        // these notes and the complete physical publication barrier.
        for address in holders {
            let id = address.actor();
            let slot = self.slot_of(id).expect("preflighted holder").index();
            self.prepare_actor_edit(id, slot);
            self.prepare_actor_edit(id, slot);
        }
        let mut work = Vec::with_capacity(rows.len());
        let buckets = self.cols.entities.buckets_mut().expect("regional cold rows");
        if rows.len() == 1 {
            let (owner, locals) = rows.pop_first().expect("nonempty holder set");
            let bucket = buckets.get_mut(&owner).expect("preflighted holder bucket");
            work.push((owner, &mut bucket.values, locals));
        } else {
            for (&owner, bucket) in buckets.iter_mut() {
                if let Some(locals) = rows.remove(&owner) {
                    work.push((owner, &mut bucket.values, locals));
                }
            }
        }
        assert!(rows.is_empty());
        let run = |(owner, actors, locals): &mut (RegionKey, &mut Vec<Option<GameEntity>>, Vec<usize>)| {
            let start = std::time::Instant::now();
            let thread = std::thread::current().id();
            for &local in locals.iter() {
                let holder = actors[local].as_mut().expect("preflighted holder row");
                techno_anim_expired(holder, expired);
                parasite_anim_expired(holder, expired);
            }
            (*owner, thread, start, std::time::Instant::now())
        };
        let (done, dispatch) = self.cols.regional_cohorts.dispatch(work, parallel, |job| Some(job.0), run);
        self.cols.regional_cohorts.record_physical_dispatch(dispatch);
        let report = RegionalBatchReport {
            writes: holders.len(),
            regions: done.len(),
            threads: done.iter().map(|d| d.1).collect::<HashSet<_>>().len(),
            overlap: done.iter().enumerate().any(|(i,a)| done[i+1..].iter().any(|b|
                a.0 != b.0 && a.1 != b.1 && a.2 < b.3 && b.2 < a.3)),
        };
        let stats = &mut self.cols.regional_anim_expiry;
        stats.phases += 1;
        stats.writes += report.writes as u64;
        stats.multi_region_phases += u64::from(report.regions > 1);
        stats.max_threads = stats.max_threads.max(report.threads);
        stats.overlap_phases += u64::from(report.overlap);
        if stats.phases == 1 || stats.phases % 120 == 0 {
            log::info!("spatial_regional_anim_expiry phases={} holders={} regions={} threads={} overlap={} actual_rows=true",
                stats.phases, stats.writes, report.regions, report.threads, report.overlap);
        }
        Some(report)
    }
}
