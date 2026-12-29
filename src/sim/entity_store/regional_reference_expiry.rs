//! Closed local reference expiry runs. The native broadcaster, not this
//! store, proves that no admitted callback can run global or recursive
//! continuations. This primitive validates actual current physical rows and
//! replays exact hand-out counts before publishing their cold-only edits.
use super::{EntityStore,RegionalAddress,RegionalWriteEvidence,RegionKey};
use crate::sim::cell_map::RegionalBatchReport;
use crate::sim::game_entity_state::GameEntity;
use std::collections::{BTreeMap,BTreeSet,HashSet};

impl EntityStore{
    pub fn regional_reference_expiry_evidence(&self)->RegionalWriteEvidence{
        self.cols.regional_reference_expiry
    }

    /// Each payload describes only a local reference edit; no ownership,
    /// position, class, hot columns, other actor or world may be modified.
    /// Repeated/foreign/stale addresses or zero hand-outs refuse the whole
    /// workset before wake/blocker/expiry journals are touched.
    pub fn publish_regional_reference_expiry<T:Copy+Send+Sync>(
        &mut self,items:&[(RegionalAddress,u8,T)],apply:impl Fn(&mut GameEntity,T)+Sync,
    )->Option<RegionalBatchReport>{
        let parallel=self.cols.regional_storage?.parallel;
        let mut seen=BTreeSet::new();
        let mut by_region=BTreeMap::<RegionKey,Vec<(usize,T)>>::new();
        for &(address,handouts,payload)in items{
            if handouts==0||!seen.insert(address.actor())||!self.regional_address_current(address){
                return None;
            }
            let slot=self.slot_of(address.actor())?.index();
            let(owner,local)=self.cols.entities.regional_location(slot)?;
            if owner!=address.region()||self.cols.entities.get(slot)?.is_none(){return None;}
            by_region.entry(owner).or_default().push((local,payload));
        }
        if items.is_empty(){return Some(RegionalBatchReport::default());}
        // Original broadcaster order, including multiple separate hand-outs.
        for &(address,count,_)in items{
            let slot=self.slot_of(address.actor()).expect("preflighted reference holder").index();
            for _ in 0..count{self.prepare_actor_edit(address.actor(),slot);}
        }
        let mut work=Vec::with_capacity(by_region.len());
        let buckets=self.cols.entities.buckets_mut().expect("physical cold rows");
        if by_region.len()==1{
            let(owner,rows)=by_region.pop_first().unwrap();
            let bucket=buckets.get_mut(&owner).expect("preflighted owner");
            work.push((owner,&mut bucket.values,rows));
        }else{
            for(&owner,bucket)in buckets.iter_mut(){
                if let Some(rows)=by_region.remove(&owner){work.push((owner,&mut bucket.values,rows));}
            }
        }
        assert!(by_region.is_empty());
        let run=|(owner,actors,rows):&mut (RegionKey,&mut Vec<Option<GameEntity>>,Vec<(usize,T)>)|{
            let start=std::time::Instant::now();
            let thread=std::thread::current().id();
            for &(local,payload)in rows.iter(){
                let entity=actors[local].as_mut().expect("admitted reference row");
                #[cfg(debug_assertions)]
                let identity=(entity.stable_id(),entity.owner(),entity.category(),entity.position.rx(),entity.position.ry());
                apply(entity,payload);
                #[cfg(debug_assertions)]
                debug_assert_eq!(identity,(entity.stable_id(),entity.owner(),entity.category(),entity.position.rx(),entity.position.ry()),
                    "local reference expiry changed identity or physical cell");
            }
            (*owner,thread,start,std::time::Instant::now())
        };
        let(done,dispatch)=self.cols.regional_cohorts.dispatch(work,parallel,|job|Some(job.0),run);
        self.cols.regional_cohorts.record_physical_dispatch(dispatch);
        let report=RegionalBatchReport{
            writes:items.len(),regions:done.len(),
            threads:done.iter().map(|d|d.1).collect::<HashSet<_>>().len(),
            overlap:done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
                a.0!=b.0&&a.1!=b.1&&a.2<b.3&&b.2<a.3)),
        };
        let stats=&mut self.cols.regional_reference_expiry;
        stats.phases+=1;
        stats.writes+=report.writes as u64;
        stats.multi_region_phases+=u64::from(report.regions>1);
        stats.max_threads=stats.max_threads.max(report.threads);
        stats.overlap_phases+=u64::from(report.overlap);
        if stats.phases==1||stats.phases%120==0||(report.regions>1&&stats.multi_region_phases==1){
            log::info!("spatial_regional_reference_expiry phases={} holders={} regions={} threads={} overlap={} actual_rows=true",
                stats.phases,stats.writes,report.regions,report.threads,report.overlap);
        }
        Some(report)
    }
}
