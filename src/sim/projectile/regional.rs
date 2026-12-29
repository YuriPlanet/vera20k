//! Physical Bullet storage behind the native stable-ID facade.
//! No second copy of live authoritative projectile state.
use super::Projectile;
use std::collections::{BTreeMap,BTreeSet};
use vera20k_sim_storage::sim::dense_id_map::DenseIdMap;
use serde::{Serialize,Serializer,Deserialize,Deserializer,ser::SerializeMap};

pub type BulletRegion=(i32,i32);

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct BulletRegionalEvidence {
    pub transfers:u64,
    pub pure_writes:u64,
    pub multi_region_phases:u64,
    pub max_threads:usize,
    pub overlap_phases:u64,
}

#[derive(Debug,Clone)]
pub(super) struct Regions {
    tile:u16,
    parallel:bool,
    owners:BTreeMap<u64,BulletRegion>,
    buckets:BTreeMap<BulletRegion,BTreeMap<u64,Projectile>>,
    evidence:BulletRegionalEvidence,
}

impl Regions {
    fn key(&self,p:&Projectile)->BulletRegion {
        let side=i32::from(self.tile)*256;
        (p.position().x.div_euclid(side),p.position().y.div_euclid(side))
    }
    fn insert_at(&mut self,id:u64,key:BulletRegion,p:Projectile) {
        assert!(self.owners.insert(id,key).is_none());
        assert!(self.buckets.entry(key).or_default().insert(id,p).is_none());
    }
    fn remove(&mut self,id:&u64)->Option<Projectile> {
        let key=self.owners.remove(id)?;
        let bucket=self.buckets.get_mut(&key).expect("bullet owner bucket");
        let p=bucket.remove(id).expect("bullet owner row");
        if bucket.is_empty(){self.buckets.remove(&key);}
        Some(p)
    }
    fn get(&self,id:&u64)->Option<&Projectile> {
        self.buckets.get(self.owners.get(id)?)?.get(id)
    }
    fn get_mut(&mut self,id:&u64)->Option<&mut Projectile> {
        self.buckets.get_mut(self.owners.get(id)?)?.get_mut(id)
    }
}

#[derive(Debug,Clone)]
pub(super) enum BulletRows {
    Dense(DenseIdMap<Projectile>),
    Regional(Regions),
}
impl Default for BulletRows {
    fn default()->Self {Self::Dense(DenseIdMap::new())}
}
impl BulletRows {
    pub(super) fn len(&self)->usize {
        match self {Self::Dense(d)=>d.len(),Self::Regional(r)=>r.owners.len()}
    }
    pub(super) fn is_empty(&self)->bool {self.len()==0}
    pub(super) fn contains_key(&self,id:&u64)->bool {self.get(id).is_some()}
    pub(super) fn get(&self,id:&u64)->Option<&Projectile> {
        match self {Self::Dense(d)=>d.get(id),Self::Regional(r)=>r.get(id)}
    }
    pub(super) fn get_mut(&mut self,id:&u64)->Option<&mut Projectile> {
        match self {Self::Dense(d)=>d.get_mut(id),Self::Regional(r)=>r.get_mut(id)}
    }
    pub(super) fn insert(&mut self,id:u64,p:Projectile)->Option<Projectile> {
        match self {
            Self::Dense(d)=>d.insert(id,p),
            Self::Regional(r)=>{
                let key=r.key(&p);
                let old=r.remove(&id);
                r.insert_at(id,key,p);old
            }
        }
    }
    pub(super) fn remove(&mut self,id:&u64)->Option<Projectile> {
        match self {Self::Dense(d)=>d.remove(id),Self::Regional(r)=>r.remove(id)}
    }
    pub(super) fn iter(&self)->impl DoubleEndedIterator<Item=(&u64,&Projectile)> {
        let (dense,regional)=match self {
            Self::Dense(d)=>(Some(d),None),
            Self::Regional(r)=>(None,Some(r)),
        };
        dense.into_iter().flat_map(|d|d.iter()).chain(
            regional.into_iter().flat_map(|r|r.owners.iter().map(move |(id,key)|
                (id,r.buckets.get(key).expect("owner bucket").get(id).expect("owner row")))))
    }
    pub(super) fn iter_mut(&mut self)->impl DoubleEndedIterator<Item=(&u64,&mut Projectile)> {
        let (dense,refs)=match self {
            Self::Dense(d)=>(Some(d),Vec::new()),
            Self::Regional(r)=>{
                let mut refs:Vec<_>=r.buckets.values_mut().flat_map(|b|b.iter_mut()).collect();
                refs.sort_unstable_by_key(|(id,_)|**id);
                (None,refs)
            }
        };
        dense.into_iter().flat_map(|d|d.iter_mut()).chain(refs)
    }
    pub(super) fn values_mut(&mut self)->impl DoubleEndedIterator<Item=&mut Projectile> {
        self.iter_mut().map(|(_,p)|p)
    }
    pub(super) fn keys(&self)->impl DoubleEndedIterator<Item=&u64> {
        self.iter().map(|(id,_)|id)
    }
    pub(super) fn enable(&mut self,tile:u16,parallel:bool)->bool {
        assert!((8..=512).contains(&tile));
        if let Self::Regional(r)=self {
            assert_eq!((r.tile,r.parallel),(tile,parallel));return false;
        }
        let Self::Dense(mut old)=std::mem::take(self) else {unreachable!()};
        let ids:Vec<_>=old.keys().copied().collect();
        let mut r=Regions{tile,parallel,owners:BTreeMap::new(),buckets:BTreeMap::new(),evidence:Default::default()};
        for id in ids {
            let p=old.remove(&id).expect("live bullet");
            let key=r.key(&p);r.insert_at(id,key,p);
        }
        assert!(old.is_empty());
        *self=Self::Regional(r);true
    }
    pub(super) fn config(&self)->Option<(u16,bool)> {
        match self {Self::Dense(_)=>None,Self::Regional(r)=>Some((r.tile,r.parallel))}
    }
    pub(super) fn owner(&self,id:u64)->Option<BulletRegion> {
        match self {Self::Dense(_)=>None,Self::Regional(r)=>r.owners.get(&id).copied()}
    }
    pub(super) fn summary(&self)->Option<(usize,usize,BulletRegionalEvidence)> {
        match self {Self::Dense(_)=>None,Self::Regional(r)=>Some((r.buckets.len(),r.owners.len(),r.evidence))}
    }
    /// Stable-ID ordered move of the same authoritative row. No Bullet
    /// constructor, pointer-expiry broadcast, or Logic registration.
    pub(super) fn relocate(&mut self)->usize {
        let Self::Regional(r)=self else {return 0;};
        let moves:Vec<_>=r.owners.iter().filter_map(|(&id,&old)|{
            let key=r.key(r.get(&id).expect("owned bullet"));
            (key!=old).then_some((id,key))
        }).collect();
        for &(id,key) in &moves {
            let p=r.remove(&id).expect("transfer source");
            r.insert_at(id,key,p);
        }
        r.evidence.transfers+=moves.len() as u64;
        moves.len()
    }
    /// The existing native pure-flight batch has no receiver callbacks.
    /// Preflight before borrowing independent owner buckets. Preserve the
    /// coordinator's original touch-log order outside the workers.
    pub(super) fn publish(&mut self,updates:Vec<(u64,Projectile)>,
        cohorts:&mut crate::sim::regional_cohorts::RegionalCohortSchedule)->bool {
        let Self::Regional(r)=self else {panic!("not regional")};
        if updates.is_empty(){return false;}
        let mut by_region:BTreeMap<BulletRegion,Vec<(u64,Projectile)>>=BTreeMap::new();
        let mut seen=BTreeSet::new();
        for (id,p) in updates {
            assert!(seen.insert(id),"duplicate native pure bullet");
            assert_eq!(id,p.id());
            let key=*r.owners.get(&id).expect("live pure bullet");
            by_region.entry(key).or_default().push((id,p));
        }
        let mut jobs=Vec::new();
        for (&key,bucket) in r.buckets.iter_mut() {
            if let Some(items)=by_region.remove(&key) {
                assert!(items.iter().all(|(id,_)|bucket.contains_key(id)));
                jobs.push((key,bucket,items));
            }
        }
        assert!(by_region.is_empty());
        let run=|(key,bucket,items):&mut (BulletRegion,&mut BTreeMap<u64,Projectile>,Vec<(u64,Projectile)>)|{
            let start=std::time::Instant::now();
            let thread=std::thread::current().id();
            let count=items.len();
            for (id,p) in items.drain(..) {*bucket.get_mut(&id).expect("owned pure bullet")=p;}
            (*key,thread,start,std::time::Instant::now(),count)
        };
        let (done, dispatch)=cohorts.dispatch(jobs,r.parallel,
            |job| Some((u16::try_from(job.0.0).ok()?,u16::try_from(job.0.1).ok()?)),run);
        cohorts.record_physical_dispatch(dispatch);
        let threads=done.iter().map(|d|d.1).collect::<std::collections::HashSet<_>>().len();
        let overlap=done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
            a.0!=b.0 && a.1!=b.1 && a.2<b.3 && b.2<a.3));
        let first=r.evidence.pure_writes==0;
        r.evidence.pure_writes+=done.iter().map(|d|d.4 as u64).sum::<u64>();
        r.evidence.multi_region_phases+=(done.len()>1) as u64;
        r.evidence.max_threads=r.evidence.max_threads.max(threads);
        r.evidence.overlap_phases+=overlap as u64;
        if first || overlap {
            log::info!("spatial_owned_bullet_flight writes={} regions={} threads={} overlap={} actual_rows=true",
                r.evidence.pure_writes,done.len(),threads,overlap);
        }
        true
    }
}
impl PartialEq for BulletRows {
    fn eq(&self,other:&Self)->bool {self.len()==other.len() && self.iter().eq(other.iter())}
}
impl Eq for BulletRows {}
impl Serialize for BulletRows {
    fn serialize<S:Serializer>(&self,s:S)->Result<S::Ok,S::Error> {
        let mut map=s.serialize_map(Some(self.len()))?;
        for (id,p) in self.iter(){map.serialize_entry(id,p)?;}
        map.end()
    }
}
impl<'de> Deserialize<'de> for BulletRows {
    fn deserialize<D:Deserializer<'de>>(d:D)->Result<Self,D::Error> {
        DenseIdMap::deserialize(d).map(Self::Dense)
    }
}
