//! Rectangular persistent navigation rows. A global row-major index is an
//! address, not storage ownership. The regional variant stores each value
//! once in its physical tile and clones only edited tiles when shared.
//! Canonical iteration and serialization do not encode the physical policy.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::{Index, IndexMut};
use std::sync::Arc;
use crate::cohorts::{RegionalCohortSchedule, WorkerBackend};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    width: usize,
    height: usize,
    tile: usize,
    columns: usize,
}
impl Layout {
    fn new(width: u16, height: u16, tile: u16) -> Option<Self> {
        if width == 0 || height == 0 || !(8..=512).contains(&tile) { return None; }
        let (width,height,tile) = (usize::from(width),usize::from(height),usize::from(tile));
        Some(Self { width,height,tile,columns:width.div_ceil(tile) })
    }
    fn len(self) -> usize { self.width*self.height }
    fn buckets(self) -> usize { self.columns*self.height.div_ceil(self.tile) }
    fn key(self, bucket: usize) -> (u16,u16) {
        ((bucket%self.columns) as u16,(bucket/self.columns) as u16)
    }
    fn location(self,index:usize)->Option<(usize,usize)> {
        if index>=self.len() {return None;}
        let (x,y)=(index%self.width,index/self.width);
        let (bx,by)=(x/self.tile,y/self.tile);
        let local_width=(self.width-bx*self.tile).min(self.tile);
        Some((by*self.columns+bx,(y%self.tile)*local_width+x%self.tile))
    }
}

#[derive(Clone, Debug)]
enum Rows<T> {
    Dense(Vec<T>),
    Tiled { layout:Layout, buckets:Vec<Arc<Vec<T>>> },
}

#[derive(Clone, Debug)]
pub struct RegionalPlane<T>(Rows<T>);

/// Measured physical publication. Different planes have separate barriers;
/// a caller must not infer overlap across them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavigationPlaneReport {
    pub writes:usize,
    pub regions:usize,
    pub threads:usize,
    pub overlap:bool,
    pub scheduled_groups:usize,
    pub coalesced_jobs:usize,
}

impl<T> From<Vec<T>> for RegionalPlane<T> {
    fn from(rows:Vec<T>)->Self {Self(Rows::Dense(rows))}
}
impl<T> RegionalPlane<T> {
    pub fn len(&self)->usize {
        match &self.0 {Rows::Dense(v)=>v.len(),Rows::Tiled{layout,..}=>layout.len()}
    }
    pub fn is_empty(&self)->bool {self.len()==0}
    #[inline]
    pub fn get(&self,index:usize)->Option<&T> {
        match &self.0 {
            Rows::Dense(v)=>v.get(index),
            Rows::Tiled{layout,buckets}=>{
                let (b,i)=layout.location(index)?;
                buckets.get(b)?.get(i)
            }
        }
    }
    pub fn iter(&self)->impl ExactSizeIterator<Item=&T>+'_ {
        (0..self.len()).map(|i|self.get(i).expect("complete rectangular row"))
    }
    pub fn dense(&self) -> Option<&[T]> {
        match &self.0 { Rows::Dense(rows) => Some(rows), Rows::Tiled { .. } => None }
    }
    pub fn tile(&self)->Option<u16> {
        match &self.0 {Rows::Dense(_)=>None,Rows::Tiled{layout,..}=>Some(layout.tile as u16)}
    }
    pub fn summary(&self)->Option<(usize,usize)> {
        match &self.0 {
            Rows::Dense(_)=>None,
            Rows::Tiled{layout,buckets}=>Some((buckets.len(),layout.len())),
        }
    }
    /// Diagnostic identity of shared physical tiles, never an ownership grant.
    pub fn shares_tile(&self, other: &Self, tile: usize) -> Option<bool> {
        match (&self.0, &other.0) {
            (Rows::Tiled { layout: a, buckets: left }, Rows::Tiled { layout: b, buckets: right }) if a == b =>
                Some(Arc::ptr_eq(left.get(tile)?, right.get(tile)?)),
            _ => None,
        }
    }
    pub fn can_enable(&self,width:u16,height:u16,tile:u16)->bool {
        Layout::new(width,height,tile).is_some_and(|new|
            new.len()==self.len() && match &self.0 {
                Rows::Dense(_)=>true,Rows::Tiled{layout,..}=>*layout==new,
            })
    }
    /// Moves the dense rows into their actual 2D tile; no retained dense copy.
    pub fn enable(&mut self,width:u16,height:u16,tile:u16)->bool {
        assert!(self.can_enable(width,height,tile),"navigation plane layout mismatch");
        if self.tile().is_some(){return false;}
        let layout=Layout::new(width,height,tile).expect("validated layout");
        let Rows::Dense(old)=std::mem::replace(&mut self.0,Rows::Dense(Vec::new())) else {unreachable!()};
        let mut buckets:Vec<Vec<T>>=(0..layout.buckets()).map(|_|Vec::new()).collect();
        for (i,value) in old.into_iter().enumerate(){
            let (b,local)=layout.location(i).expect("valid row");
            debug_assert_eq!(buckets[b].len(),local);
            buckets[b].push(value);
        }
        self.0=Rows::Tiled{layout,buckets:buckets.into_iter().map(Arc::new).collect()};
        true
    }
}
impl<T:Clone> RegionalPlane<T> {
    #[inline]
    pub fn get_mut(&mut self,index:usize)->Option<&mut T> {
        match &mut self.0 {
            Rows::Dense(v)=>v.get_mut(index),
            Rows::Tiled{layout,buckets}=>{
                let (b,i)=layout.location(index)?;
                Arc::make_mut(buckets.get_mut(b)?).get_mut(i)
            }
        }
    }
    pub fn canonical(&self)->Cow<'_,[T]> {
        match &self.0 {
            Rows::Dense(v)=>Cow::Borrowed(v),
            Rows::Tiled{..}=>Cow::Owned(self.iter().cloned().collect()),
        }
    }
    pub fn to_vec(&self)->Vec<T>{self.canonical().into_owned()}
    /// Explicitly materialize canonical dense storage.
    pub fn materialize_dense_mut(&mut self)->&mut Vec<T> {
        if self.tile().is_some(){self.0=Rows::Dense(self.to_vec());}
        match &mut self.0{Rows::Dense(v)=>v,Rows::Tiled{..}=>unreachable!()}
    }
}
impl<T:Clone+Send+Sync> RegionalPlane<T> {
    fn prepare_unique(&self, edits: impl IntoIterator<Item=(usize,T)>)
        -> Option<(Layout,BTreeMap<usize,Vec<(usize,T)>>)> {
        let Rows::Tiled{layout,buckets}=&self.0 else{return None;};
        let layout=*layout;
        let mut by_bucket=BTreeMap::<usize,Vec<(usize,T)>>::new();
        let mut seen=BTreeSet::new();
        for (index,value) in edits {
            let (bucket,local)=layout.location(index)?;
            if !seen.insert(index)||buckets.get(bucket)?.get(local).is_none(){return None;}
            by_bucket.entry(bucket).or_default().push((local,value));
        }
        Some((layout,by_bucket))
    }

    /// Complete write-before validation for one physical plane: tiled layout,
    /// capacity, distinct in-range logical indices and actual local rows.
    /// No tile, history or data is touched by this probe.
    pub fn preflight_unique(&self, edits:&[(usize,T)]) -> bool {
        self.prepare_unique(edits.iter().cloned()).is_some()
    }

    /// Complete, distinct addresses must be established before any physical
    /// tile is borrowed or copy-on-written. Only local rows reach workers.
    pub fn publish_unique<B: WorkerBackend>(&mut self,edits:Vec<(usize,T)>,parallel:bool,
        schedule:&RegionalCohortSchedule)->Option<NavigationPlaneReport> {
        let (layout,mut by_bucket)=self.prepare_unique(edits)?;
        let writes=by_bucket.values().map(Vec::len).sum::<usize>();
        let Rows::Tiled{buckets,..}=&mut self.0 else{return None;};
        let mut work=Vec::with_capacity(by_bucket.len());
        for (bucket,rows) in buckets.iter_mut().enumerate(){
            if let Some(items)=by_bucket.remove(&bucket){work.push((layout.key(bucket),rows,items));}
        }
        assert!(by_bucket.is_empty());
        let run=|(key,rows,items):&mut ((u16,u16),&mut Arc<Vec<T>>,Vec<(usize,T)>)|{
            let start=std::time::Instant::now();
            let thread=std::thread::current().id();
            let rows=Arc::make_mut(&mut **rows);
            for (i,value) in items.drain(..){rows[i]=value;}
            (*key,thread,start,std::time::Instant::now())
        };
        let (done,dispatch)=schedule.dispatch::<B, _, _>(work,parallel,|job|Some(job.0),run);
        Some(NavigationPlaneReport{
            writes,regions:done.len(),
            threads:done.iter().map(|d|d.1).collect::<HashSet<_>>().len(),
            overlap:done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
                a.0!=b.0&&a.1!=b.1&&a.2<b.3&&b.2<a.3)),
            scheduled_groups:dispatch.scheduled_groups,coalesced_jobs:dispatch.coalesced_jobs,
        })
    }
}
impl<T> Index<usize> for RegionalPlane<T>{
    type Output=T;
    fn index(&self,i:usize)->&T{self.get(i).expect("navigation index")}
}
impl<T:Clone> IndexMut<usize> for RegionalPlane<T>{
    fn index_mut(&mut self,i:usize)->&mut T{self.get_mut(i).expect("navigation index")}
}
impl<T:PartialEq> PartialEq for RegionalPlane<T>{
    fn eq(&self,other:&Self)->bool{self.len()==other.len()&&self.iter().eq(other.iter())}
}
impl<T:Eq> Eq for RegionalPlane<T>{}
