//! Host-side diagnostics only. These clocks never decide a mission, change
//! a cadence, or enter replay/simulation state. Disabled: no clock reads.
use crate::sim::control::observation::{MemoStats,MEMO_COUNT,MEMO_NAMES,Observation,ShotProjectionStats,PerimeterStats,SpatialRangeStats,RouteMemoStats};
use crate::util::time::Instant;

const PHASES:[&str;7]=["observation","strategy","production","specialists","tactical","fronts","final_review"];
const PERIOD:u64=600;
const LATENCY_US:[u128;10]=[100,250,500,1000,2000,4000,8000,16000,32000,64000];
fn latency_bucket(nanos:u128)->usize{
    LATENCY_US.iter().position(|us|nanos<=us.saturating_mul(1000))
        .unwrap_or(LATENCY_US.len())
}
fn p95_upper(hist:&[u64;11],samples:u64)->Option<u128>{
    if samples==0{return None;}
    let rank=samples.saturating_mul(95).div_ceil(100);
    let mut seen=0u64;
    for (i,count) in hist.iter().enumerate(){
        seen=seen.saturating_add(*count);
        if seen>=rank{return LATENCY_US.get(i).copied();}
    }
    None
}

pub(super) struct Clock {
    last:Option<Instant>,
    nanos:[u128;PHASES.len()],
}

impl Clock {
    pub(super) fn start(enabled:bool)->Self {
        Self{last:enabled.then(Instant::now),nanos:[0;PHASES.len()]}
    }
    pub(super) fn stamp(&mut self,phase:usize) {
        if let Some(last)=self.last.take() {
            let now=Instant::now();
            self.nanos[phase]=self.nanos[phase].saturating_add(now.duration_since(last).as_nanos());
            self.last=Some(now);
        }
    }
    pub(super) fn finish(mut self)->Option<[u128;PHASES.len()]> {
        self.last.as_ref()?;
        self.stamp(PHASES.len()-1);
        Some(self.nanos)
    }
}

#[derive(Debug,Default)]
pub(super) struct Meter {
    samples:u64,
    total:[u128;PHASES.len()],
    peak:u128,
    latency:[u64;11],
    queries:[MemoStats;MEMO_COUNT],
    shots:ShotProjectionStats,
    perimeter:PerimeterStats,
    spatial:SpatialRangeStats,
    route:RouteMemoStats,
    orders:u64,
    intents:u64,
}

impl Meter {
    pub(super) fn record(&mut self,obs:&Observation<'_>,nanos:[u128;PHASES.len()],
        own:usize,known:usize,orders:usize,intents:usize) {
        self.samples=self.samples.saturating_add(1);
        let frame=nanos.iter().copied().fold(0u128,u128::saturating_add);
        self.peak=self.peak.max(frame);
        let bucket=latency_bucket(frame);
        self.latency[bucket]=self.latency[bucket].saturating_add(1);
        for (sum,value) in self.total.iter_mut().zip(nanos){
            *sum=sum.saturating_add(value);
        }
        for (sum,value) in self.queries.iter_mut().zip(obs.decision_memo_stats()){
            sum.hits=sum.hits.saturating_add(value.hits);
            sum.misses=sum.misses.saturating_add(value.misses);
            sum.bypass=sum.bypass.saturating_add(value.bypass);
        }
        self.shots.merge(obs.decision_shot_stats());
        self.perimeter.merge(obs.decision_perimeter_stats());
        self.spatial.merge(obs.decision_spatial_range_stats());
        self.route.merge(obs.decision_route_memo_stats());
        self.orders=self.orders.saturating_add(orders as u64);
        self.intents=self.intents.saturating_add(intents as u64);
        if self.samples<PERIOD{return;}
        let n=u128::from(self.samples);
        let phase:Vec<_>=PHASES.iter().zip(self.total).map(|(name,t)|format!("{name}={}",t/n/1000)).collect();
        let total=self.total.iter().copied().fold(0u128,u128::saturating_add);
        log::info!("auto play: stable_u13_profile tick={} samples={} own={} known={} mean_us={} peak_us={} orders={} intents={} phase_mean_us {}",
            obs.tick(),self.samples,own,known,total/n/1000,self.peak/1000,self.orders,self.intents,phase.join(" "));
        log::info!("auto play: stable_u19_latency tick={} samples={} p95_upper_us={} buckets={:?}",
            obs.tick(),self.samples,p95_upper(&self.latency,self.samples)
                .map_or_else(||"over64000".to_string(),|x|x.to_string()),self.latency);
        let memo:Vec<_>=MEMO_NAMES.iter().zip(self.queries).map(|(name,s)|
            format!("{name}={}/{}/{}",s.hits,s.misses,s.bypass)).collect();
        log::info!("auto play: stable_u13_cache tick={} hit/miss/capacity_bypass {}",
            obs.tick(),memo.join(" "));
        log::info!("auto play: p1_shot_projection tick={} samples={} enabled={} full_queries={} target_queries={} projection_passes={} projected_rows={} index_builds={} indexed_rows={}",
            obs.tick(),self.samples,obs.decision_shot_cache_enabled(),self.shots.full_queries,
            self.shots.target_queries,self.shots.projection_passes,self.shots.projected_rows,
            self.shots.index_builds,self.shots.indexed_rows);
        log::info!("auto play: p1_perimeter_projection tick={} samples={} enabled={} queries={} hits={} scans={} bypasses={} offsets={} emitted_rows={} stores={} stored_rows={}",
            obs.tick(),self.samples,obs.decision_perimeter_cache_enabled(),
            self.perimeter.queries,self.perimeter.hits,self.perimeter.scans,
            self.perimeter.bypasses,self.perimeter.offsets,self.perimeter.emitted_rows,
            self.perimeter.stores,self.perimeter.stored_rows);
        log::info!("auto play: p1_spatial_range tick={} samples={} enabled={} queries={} column_queries={} range_seeks={} bucket_entries={} selected_buckets={} candidate_rows={}",
            obs.tick(),self.samples,obs.decision_spatial_range_enabled(),
            self.spatial.queries,self.spatial.column_queries,self.spatial.range_seeks,
            self.spatial.bucket_entries,self.spatial.selected_buckets,self.spatial.candidate_rows);
        log::info!("auto play: p1_route_memo tick={} samples={} enabled={} searches={} queries={} evaluations={} hits={} allocations={} allocated_cells={}",
            obs.tick(),self.samples,obs.decision_route_memo_enabled(),
            self.route.searches,self.route.queries,self.route.evaluations,self.route.hits,
            self.route.allocations,self.route.allocated_cells);
        *self=Self::default();
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u19_histogram_p95_is_a_bucket_upper_bound(){
    let mut hist=[0u64;11];
    hist[0]=94;hist[3]=6;
    assert_eq!(latency_bucket(100_000),0);
    assert_eq!(latency_bucket(100_001),1);
    assert_eq!(p95_upper(&hist,100),Some(1000));
    hist[10]=10;
    assert_eq!(p95_upper(&hist,110),None);
}
