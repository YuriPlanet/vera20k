//! Offline scale acceptance only. Never feeds observations back to the brain.
//! Actual native roster, directed alliance topology and consumed map identity.
use serde_json::{json,Value};
use std::collections::BTreeSet;
use std::time::Instant;
use vera20k_core::headless_scenario::HeadlessScenario;
use vera20k_core::sim::control::observation::Observation;
use vera20k_core::sim::intern::InternedId;
use vera20k_core::sim::world::Simulation;

// Inclusive upper bounds in nanoseconds. Keep exact diagnostic budget
// boundaries in the histogram; the final bin is strictly above 10 seconds.
// No per-frame timing list is allocated or retained.
const LATENCY_BOUNDS_NS:[u64;18]=[
    250_000,500_000,1_000_000,2_000_000,4_000_000,8_000_000,
    16_666_667,25_000_000,33_333_333,50_000_000,66_666_667,
    100_000_000,200_000_000,500_000_000,1_000_000_000,
    2_000_000_000,5_000_000_000,10_000_000_000,
];
const LATENCY_BINS:usize=LATENCY_BOUNDS_NS.len()+1;

#[derive(Default)]
struct Stage {
    total_ns:u64,
    max_ns:u64,
    bins:[u64;LATENCY_BINS],
}

impl Stage {
    fn record(&mut self,ns:u64) {
        self.total_ns=self.total_ns.saturating_add(ns);
        self.max_ns=self.max_ns.max(ns);
        let bin=LATENCY_BOUNDS_NS.partition_point(|&upper|upper<ns);
        self.bins[bin]=self.bins[bin].saturating_add(1);
    }
}

pub(super) fn validate_count(count:usize,scale:bool)->Result<(),String> {
    let max=vera20k_core::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT-1;
    if count>max || (scale&&count==0) {
        return Err(format!("--opponents must be 1..={max} for scale receipt (maximum {max} for any match)"));
    }
    Ok(())
}

fn topology(sim:&Simulation,local:InternedId,enemies:&[InternedId])->(usize,usize) {
    let allies=sim.house_alliances();
    let interner=sim.interner();
    let local_edges=enemies.iter().map(|&id|
        usize::from(allies.is_allied(interner,local,id))+
        usize::from(allies.is_allied(interner,id,local))).sum();
    let enemy_edges=enemies.iter().map(|&id|enemies.iter().filter(|&&other|
        id!=other&&allies.is_allied(interner,id,other)).count()).sum();
    (local_edges,enemy_edges)
}

fn roster(sim:&Simulation,local:InternedId,enemies:&[InternedId])->Result<Vec<Value>,String> {
    std::iter::once(local).chain(enemies.iter().copied()).map(|id|{
        let house=sim.houses().get(&id).ok_or("scale receipt: missing native house")?;
        let obs=Observation::new(sim,id);
        Ok(json!({"house":sim.interner().resolve(id),"human":house.is_human(),
            "profile":format!("{:?}",house.ai_profile()),"difficulty":format!("{:?}",house.difficulty()),
            "tech":house.tech_level(),"country":house.country().map(|c|sim.interner().resolve(c)),
            "defeated":house.is_defeated(),"objects":obs.own_entities().count(),
            "credits":obs.credits()}))
    }).collect()
}

pub(super) fn start(scenario:&HeadlessScenario,local:InternedId,enemies:&[InternedId],
    requested:usize,allied:bool,ticks:u64,progress:u64,per_frame:usize,preflight:bool,
    country:vera20k_core::skirmish_launch::LaunchCountry,
    opponent:vera20k_core::skirmish_launch::LaunchCountry,
    difficulty:vera20k_core::skirmish_launch::AiDifficulty)
    ->Result<(),String>{
    let sim=&scenario.runtime.simulation;
    let active:Vec<_>=sim.houses().order().iter().copied().filter(|id|
        sim.houses().get(id).is_some_and(|h|!h.multiplay_passive())).collect();
    let expected:BTreeSet<_>=std::iter::once(local).chain(enemies.iter().copied()).collect();
    let actual:BTreeSet<_>=active.iter().copied().collect();
    if enemies.len()!=requested || active.len()!=requested+1 || actual!=expected
        || expected.len()!=requested+1 || !sim.houses().get(&local).is_some_and(|h|h.is_human()) {
        return Err(format!("scale receipt: requested {requested} computers but native active roster has {} houses / {} computers",
            active.len(),enemies.len()));
    }
    let rules=&scenario.runtime.resources.rules;
    for (id,expected_country) in std::iter::once((local,country))
        .chain(enemies.iter().map(|&id|(id,opponent))) {
        let house=sim.houses().get(&id).ok_or("scale receipt: missing participant")?;
        let expected_name=rules.country_name(expected_country.index())
            .ok_or("scale receipt: requested country missing in native rules")?;
        if !house.country().is_some_and(|c|sim.interner().resolve(c).eq_ignore_ascii_case(expected_name))
            || (id!=local&&house.difficulty().table_index()!=difficulty.as_i32() as usize) {
            return Err("scale receipt: actual native country or computer difficulty mismatch".into());
        }
    }
    let (local_edges,enemy_edges)=topology(sim,local,enemies);
    let expected_edges=if allied {requested*(requested-1)}else{0};
    if local_edges!=0||enemy_edges!=expected_edges {
        return Err(format!("scale receipt: native topology mismatch: local_edges={local_edges} enemy_edges={enemy_edges} expected={expected_edges}"));
    }
    let (map_bytes,map_sha256)=scenario.source.physical_identity()
        .ok_or("scale receipt requires exact authored map payload identity")?;
    let capacity=vera20k_core::map::waypoints::skirmish_player_capacity(&scenario.map.ini);
    let authored=vera20k_core::map::waypoints::multiplayer_start_waypoints_for_capacity(
        &scenario.map.waypoints,capacity);
    let distinct:BTreeSet<_>=authored.iter().map(|w|(w.rx,w.ry)).collect();
    let rows=roster(sim,local,enemies)?;
    if rows.iter().any(|r|r["objects"].as_u64()==Some(0)||r["defeated"].as_bool()!=Some(false)) {
        return Err("scale receipt: a native participant has no opening objects or is already defeated".into());
    }
    let options=sim.session().game_options();
    println!("autoplay-match: scale_start {}",json!({
        "schema":2,"latency_bounds_ns":LATENCY_BOUNDS_NS,
        "requested":requested,"actual":enemies.len(),"active_houses":active.len(),
        "seed":sim.session().seed(),"map":sim.session().map_name(),"map_bytes":map_bytes,
        "map_sha256":map_sha256,"rules_hash":format!("{:016x}",scenario.runtime.resources.rules.simulation_config_hash()),
        "map_capacity":capacity,"authored_starts":authored.len(),"distinct_authored_starts":distinct.len(),
        "local_edges":local_edges,"enemy_edges":enemy_edges,"topology":if allied{"allied"}else{"ffa"},
        "ticks":ticks,"progress":progress,"per_frame":per_frame,"preflight":preflight,
        "game_options":options,"houses":rows
    }));
    Ok(())
}

/// Separate measured host wall-time from native frame advancement. Excludes
/// snapshots, scale logs, hashing, loading, and most runner loop overhead.
/// Timers include any logging inside these two calls; not CPU time.
#[derive(Default)]
pub(super) struct Timing {
    frames:u64,host:Stage,advance:Stage,combined:Stage,last_host_ns:u64,
}

impl Timing {
    pub(super) fn new()->Self {Self::default()}
    fn nanos(start:Instant)->u64 {start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64}
    pub(super) fn host(&mut self,start:Instant) {
        let ns=Self::nanos(start);
        self.host.record(ns);
        self.last_host_ns=ns;
    }
    pub(super) fn advance(&mut self,start:Instant) {
        let ns=Self::nanos(start);
        self.advance.record(ns);
        self.combined.record(self.last_host_ns.saturating_add(ns));
        self.frames=self.frames.saturating_add(1);
    }
    pub(super) fn sample(&self,sim:&Simulation,local:InternedId,enemies:&[InternedId],tick:u64)
        ->Result<(),String>{
        let rows=roster(sim,local,enemies)?;
        let (local_edges,enemy_edges)=topology(sim,local,enemies);
        println!("autoplay-match: scale_sample {}",json!({"tick":tick,"frames":self.frames,
            "host_ns":self.host.total_ns,"host_max_ns":self.host.max_ns,
            "advance_ns":self.advance.total_ns,"advance_max_ns":self.advance.max_ns,
            "combined_ns":self.combined.total_ns,"combined_max_ns":self.combined.max_ns,
            "latency_hist":{"host":self.host.bins,"advance":self.advance.bins,"combined":self.combined.bins},
            "local_edges":local_edges,"enemy_edges":enemy_edges,"houses":rows}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_scale_latency_inclusive_bounds_and_overflow() {
        let mut s=Stage::default();
        for ns in [0,250_000,250_001,16_666_667,16_666_668,10_000_000_000,10_000_000_001] {
            s.record(ns);
        }
        assert_eq!(s.bins.iter().sum::<u64>(),7);
        assert_eq!(s.bins[0],2);
        assert_eq!(s.bins[1],1);
        assert_eq!(s.bins[6],1);
        assert_eq!(s.bins[7],1);
        assert_eq!(s.bins[LATENCY_BINS-2],1);
        assert_eq!(s.bins[LATENCY_BINS-1],1);
        assert_eq!(s.max_ns,10_000_000_001);
        assert_eq!(s.total_ns,20_033_833_337);
    }

    #[test]
    fn native_scale_argument_does_not_wrap_raw_slots() {
        assert!(validate_count(1,true).is_ok());
        assert!(validate_count(119,true).is_ok());
        assert!(validate_count(120,true).is_err());
        assert!(validate_count(256,false).is_err());
        assert!(validate_count(usize::MAX,false).is_err());
        assert!(validate_count(0,true).is_err());
        assert!(validate_count(0,false).is_ok()); // legacy one-computer default
    }
}
