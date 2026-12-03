//! Low-frequency strategic reading, not a command owner. The coarse field is
//! AP014's shared representation; tactical safety and native admission stay
//! with their existing owners. No negative sample proves disconnection.
use std::collections::{BTreeMap, BTreeSet};
use std::cmp::Reverse;
use crate::rules::object_type::{FactoryType,ObjectCategory};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{EnemyEntity,Engage,Observation};
use crate::sim::control::spatial_field::{self as field,Field,Layout,TileKnowledge};
use super::{AssistBrain,census::{Census,Slot,Unit},advance::cell_distance};

type Cell=(u16,u16);
const CORE_TICKS:u64=30;
const BOARD_TICKS:u64=300;
const STALL_TICKS:u64=900;
const MAX_CORE_CONTACTS:usize=32;
const MAX_ROUTE_ACTORS:usize=8;
const MAX_ROUTE_TARGETS:usize=8;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
#[repr(usize)]
enum Policy {Hold,Take,Contest,Contain,Bypass,Raid,Scout}

/// Value/pressure labels are proposals, never permission to enter a tile.
fn policy(v:&[u32;field::CHANNELS],knowledge:TileKnowledge,ore:u32)->Policy {
    if v[field::OWN_ASSET]>0 {return Policy::Hold;}
    if knowledge==TileKnowledge::Unknown {return Policy::Scout;}
    if v[field::CONTROL]>0 || v[field::UNRESOLVED]>0 {return Policy::Contain;}
    let pressure=v[field::GROUND].saturating_add(v[field::AIR]);
    if v[field::HOSTILE_ASSET]>0 {
        if pressure>0 && (v[field::FRIENDLY]==0 || pressure>v[field::FRIENDLY]) {Policy::Contain}
        else if v[field::FRIENDLY]>0 {Policy::Contest}
        else {Policy::Raid}
    }else if pressure>0 {
        if v[field::FRIENDLY]>0 {Policy::Contest}else{Policy::Contain}
    }else if ore>0 {Policy::Take}else{Policy::Bypass}
}

#[derive(Clone,Copy,Debug)]
struct Region {policy:Policy,ore:u32}
#[derive(Default,Debug)]
struct Stall {since:Option<u64>,last:Option<u64>}
impl Stall {
    fn sample(&mut self,now:u64,waiting:bool)->bool {
        if !waiting {self.since=None;self.last=None;return false;}
        if self.last.is_none_or(|t|now<t||now.saturating_sub(t)>BOARD_TICKS) {self.since=Some(now);}
        self.last=Some(now);
        now.saturating_sub(*self.since.get_or_insert(now))>=STALL_TICKS
    }
}
fn waiting_for_front(available:usize,idle:usize,live:bool)->bool {
    !live && available>=6 && idle>=6 && idle>=available.div_ceil(2)
}
fn sole(rows:&[u64])->Option<u64>{if let [id]=rows{Some(*id)}else{None}}

#[derive(Default,Debug)]
pub(super) struct Board {
    core_at:Option<u64>,
    core:BTreeMap<u64,u64>, // visible attacker -> sole production/income asset
    field_at:Option<u64>,
    layout:Option<Layout>,
    regions:Vec<Region>,
    stall:Stall,
    shore:Option<EnemyEntity>,
}
impl Board {
    pub(super) fn core_at_risk(&self)->bool{!self.core.is_empty()}
    pub(super) fn core_contacts(&self)->&BTreeMap<u64,u64>{&self.core}
    pub(super) fn core_targeted(&self,id:u64)->bool{self.core.values().any(|target|*target==id)}
    fn region(&self,cell:Cell)->Option<Region>{
        let l=self.layout?;let (x,y)=l.tile(cell)?;self.regions.get(y*l.width+x).copied()
    }
    fn read_regions(&mut self,field:Field,ore:&BTreeMap<Cell,u8>)->[usize;7]{
        let l=field.layout;
        let mut stock=vec![0u32;l.width*l.height];
        for (&cell,&stage) in ore {
            if let Some((x,y))=l.tile(cell){
                let n=&mut stock[y*l.width+x];*n=n.saturating_add(u32::from(stage)+1);
            }
        }
        let mut counts=[0;7];self.regions.clear();
        for y in 0..l.height{for x in 0..l.width{
            let c=l.center(x,y);let n=stock[y*l.width+x];
            let p=policy(field.at(c).expect("layout center"),
                field.knowledge_at(c).unwrap_or(TileKnowledge::Unknown),n);
            counts[p as usize]+=1;self.regions.push(Region{policy:p,ore:n});
        }}
        self.layout=Some(l);counts
    }
    fn refresh_core(&mut self,rules:&RuleSet,obs:&Observation<'_>,census:&Census,sightings:&[EnemyEntity]){
        // Do not carry a stale hostile ID through fog, ownership changes or
        // a change of its actual target. New contacts are sampled every 30.
        self.core.retain(|&attacker,target|obs.owns_object(*target)
            &&obs.observed_object_cell(*target).is_some()
            &&obs.intelligence_contact(rules,attacker)
            &&obs.attack_target(attacker)==Some(*target));
        let now=obs.tick();
        if self.core_at.is_some_and(|at|now>=at&&now-at<CORE_TICKS){return;}
        self.core_at=Some(now);self.core.clear();
        let (mut yards,mut bays,mut factories)=(Vec::new(),Vec::new(),Vec::new());
        for u in census.units.iter().filter(|u|u.slot==Slot::Building
            &&obs.owns_object(u.entity_id)&&obs.observed_object_cell(u.entity_id).is_some()){
            if u.traits.yard{yards.push(u.entity_id);}
            if u.traits.refinery{bays.push(u.entity_id);}
            if obs.object_type(rules,u.type_id).is_some_and(|ty|
                ty.factory_type()==Some(FactoryType::UnitType)&&!ty.naval
                &&!rules.shipyard_types.iter().any(|name|name==&ty.id)){
                factories.push(u.entity_id);
            }
        }
        let core:BTreeSet<_>=[sole(&yards),sole(&bays),sole(&factories)].into_iter().flatten().collect();
        if core.is_empty(){return;}
        let mut rows:Vec<_>=sightings.iter().filter_map(|e|{
            if !obs.intelligence_contact(rules,e.entity_id){return None;}
            let target=obs.attack_target(e.entity_id)?;
            if !core.contains(&target){return None;}
            let cell=obs.observed_object_cell(target)?;
            Some((cell_distance(e.cell,cell),e.entity_id,target,*e))
        }).collect();
        rows.sort_unstable_by_key(|r|(r.0,r.1,r.2));
        for (distance,actor,target,e) in rows.into_iter().take(MAX_CORE_CONTACTS){
            let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
            if ty.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,actor){continue;}
            // Direct target and actual compatible reach, not a rough tile
            // count. Do not alarm for a distant march or a harmless pointer.
            if !obs.can_hurt(rules,actor,target){continue;}
            let engage=obs.engage(rules,actor,target);
            if engage==Engage::Cannot{continue;}
            let reach=super::tactics::actual_threat_reach(rules,obs,actor,target);
            if core_pressure(distance,reach,engage==Engage::Ready){
                self.core.insert(actor,target);
            }
        }
    }
}
fn core_pressure(distance:i32,reach:i32,ready:bool)->bool{
    ready || (reach>0 && distance<=reach.saturating_add(2))
}

fn ground_pool<'a>(brain:&'a AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Vec<&'a Unit>{
    brain.census.units.iter().filter(|u|brain.census.main_available(u)
        &&super::census::ground_combatant(rules,obs,u)
        &&!brain.census.exclusive.contains(&u.entity_id)
        &&!u.traits.scout&&!u.traits.suicide&&!u.traits.captures
        &&!brain.joint_ops.reserves(u.entity_id)
        &&brain.tracked.tasks.get(u.entity_id).is_none()).collect()
}

/// Positive ground witnesses cancel this supplemental shore candidate. A
/// negative sample is only a reason to consider another domain; it is not
/// a proof that every ground unit is blocked, or that an ocean route is safe.
fn ground_witness(rules:&RuleSet,obs:&Observation<'_>,sample:&[&Unit],e:EnemyEntity)->bool{
    let perimeter=super::orders::building_perimeter(rules,obs,e.entity_id);
    sample.iter().any(|u|{
        let id=u.entity_id;
        if obs.can_contribute_attack(rules,id,e.entity_id)
            &&obs.engage(rules,id,e.entity_id)==Engage::Ready {return true;}
        obs.object_type(rules,u.type_id).is_some_and(|ty|perimeter.iter().any(|p|
            obs.is_cell_visible(p.0,p.1)&&obs.can_reach(ty.movement_zone,u.cell,*p)))
    })
}
fn rank_region(r:Option<Region>)->(u8,Reverse<u32>){
    let p=r.map(|r|r.policy);
    (match p{Some(Policy::Raid)=>0,Some(Policy::Contest)=>1,Some(Policy::Contain)=>2,_=>3},
        Reverse(r.map_or(0,|r|r.ore)))
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,sightings:&[EnemyEntity]){
    if !super::sbe_enabled()||(!obs.forces_enabled()&&!obs.production_enabled()){
        brain.board=Board::default();return;
    }
    brain.board.refresh_core(rules,obs,&brain.census,sightings);
    let now=obs.tick();
    if brain.board.field_at.is_some_and(|at|now>=at&&now-at<BOARD_TICKS){return;}
    brain.board.field_at=Some(now);brain.board.shore=None;
    // No graph rebuild here: the shadow graph is separately budgeted. Use
    // positive native connectivity witnesses for the few candidate routes.
    let Some((field,truncated))=super::intelligence::strategic_field(rules,obs)else{
        brain.board.layout=None;brain.board.regions.clear();brain.board.stall.sample(now,false);return;
    };
    let counts=brain.board.read_regions(field,&brain.expansion_ore);
    let (available,idle,live)={
        let pool=ground_pool(brain,rules,obs);
        (pool.len(),pool.iter().filter(|u|obs.attack_target(u.entity_id).is_none()
            &&obs.destination(u.entity_id).is_none()&&obs.own_destination_object(u.entity_id).is_none()).count(),
            super::advance::ordinary::has_live_front(brain,obs))
    };
    let waiting=obs.forces_enabled()&&!brain.board.core_at_risk()&&!brain.director.under_attack_now()
        &&!brain.mobilization.active()&&brain.blackout.is_none()&&obs.has_zone_grid()
        &&!truncated&&waiting_for_front(available,idle,live);
    let stalled=brain.board.stall.sample(now,waiting);
    if stalled {
        let mut pool=ground_pool(brain,rules,obs);
        pool.sort_unstable_by_key(|u|u.entity_id);
        let n=pool.len();if n>0{pool.rotate_left(((now/BOARD_TICKS) as usize).wrapping_mul(MAX_ROUTE_ACTORS)%n);}
        let sample=&pool[..pool.len().min(MAX_ROUTE_ACTORS)];
        let home=brain.census.base_cell;
        let mut targets:Vec<_>=sightings.iter().copied().filter(|e|
            obs.intelligence_contact(rules,e.entity_id)&&!obs.visible_enemy_invulnerable(e.entity_id)
            &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building)
            &&!super::orders::active_capture_prize(brain,rules,obs,*e)).collect();
        targets.sort_unstable_by_key(|e|{
            let capital=obs.object_type(rules,e.type_id).is_some_and(|t|t.factory_type().is_some()||t.resource_destination);
            (!capital,rank_region(brain.board.region(e.cell)),home.map_or(i32::MAX,|h|cell_distance(h,e.cell)),e.entity_id)
        });
        // Rotate the bounded target window to avoid a permanently blocked
        // first row. No mass retarget or strategic unit reservation here.
        let n=targets.len();if n>0{targets.rotate_left(((now/BOARD_TICKS) as usize).wrapping_mul(MAX_ROUTE_TARGETS)%n);}
        let selected=targets.into_iter().take(MAX_ROUTE_TARGETS).find(|e|
            !ground_witness(rules,obs,sample,*e)&&super::naval::strategic_shore_possible(brain,rules,obs,*e));
        brain.board.shore=selected;
    }
    log::info!("auto play: ap017_board tick={now} hold={} take={} contest={} contain={} bypass={} raid={} scout={} core_contacts={} available={available} idle={idle} live_front={live} stalled={stalled} shore={:?} truncated={truncated}",
        counts[0],counts[1],counts[2],counts[3],counts[4],counts[5],counts[6],brain.board.core.len(),brain.board.shore.map(|e|e.entity_id));
}

/// Revalidate before each consumer; a 300-tick regional decision cannot
/// authorize a hidden target or destruction of an active capture prize.
pub(super) fn shore_target(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Option<EnemyEntity>{
    let e=brain.board.shore?;
    if brain.board.field_at.is_none_or(|at|obs.tick()<at||obs.tick().saturating_sub(at)>=BOARD_TICKS)
        ||!obs.forces_enabled()||brain.board.core_at_risk()||brain.director.under_attack_now()
        ||brain.mobilization.active()||brain.blackout.is_some()
        ||super::advance::ordinary::has_live_front(brain,obs)
        ||!obs.intelligence_contact(rules,e.entity_id)
        ||obs.observed_object_cell(e.entity_id)!=Some(e.cell)
        ||!obs.entity_type(rules,e.entity_id).is_some_and(|actual|
            actual.category==ObjectCategory::Building
            &&obs.object_type(rules,e.type_id).is_some_and(|record|record.id==actual.id))
        ||obs.visible_enemy_invulnerable(e.entity_id)
        ||super::orders::active_capture_prize(brain,rules,obs,e){return None;}
    Some(e)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests{
    use super::*;
    #[test]
    fn ap017_unknown_and_control_are_not_territorial_safety(){
        let mut v=[0;field::CHANNELS];
        assert_eq!(policy(&v,TileKnowledge::Unknown,100),Policy::Scout);
        v[field::CONTROL]=1;assert_eq!(policy(&v,TileKnowledge::Visible,100),Policy::Contain);
        v[field::OWN_ASSET]=1;assert_eq!(policy(&v,TileKnowledge::Visible,100),Policy::Hold);
    }
    #[test]
    fn ap017_board_distinguishes_ore_and_hostile_objectives(){
        let mut v=[0;field::CHANNELS];
        assert_eq!(policy(&v,TileKnowledge::Explored,0),Policy::Bypass);
        assert_eq!(policy(&v,TileKnowledge::Visible,4),Policy::Take);
        v[field::HOSTILE_ASSET]=1;assert_eq!(policy(&v,TileKnowledge::Visible,0),Policy::Raid);
        v[field::GROUND]=1;assert_eq!(policy(&v,TileKnowledge::Visible,0),Policy::Contain);
        v[field::FRIENDLY]=2;assert_eq!(policy(&v,TileKnowledge::Visible,0),Policy::Contest);
        v[field::GROUND]=4;assert_eq!(policy(&v,TileKnowledge::Visible,0),Policy::Contain);
    }
    #[test]
    fn ap017_stall_requires_continuous_samples_and_real_idle_surplus(){
        let mut s=Stall::default();
        assert!(!waiting_for_front(20,9,false));assert!(!waiting_for_front(20,20,true));
        assert!(waiting_for_front(20,10,false));
        for t in [0,300,600]{assert!(!s.sample(t,true));}
        assert!(s.sample(900,true));assert!(!s.sample(1200,false));
        assert!(!s.sample(1500,true));assert!(!s.sample(2400,true));
    }
    #[test]
    fn ap017_core_alarm_requires_sole_asset_and_local_compatible_pressure(){
        assert_eq!(sole(&[]),None);assert_eq!(sole(&[7]),Some(7));assert_eq!(sole(&[7,8]),None);
        assert!(!core_pressure(30,7,false));assert!(!core_pressure(0,0,false));
        assert!(core_pressure(9,7,false));assert!(core_pressure(20,3,true));
    }
}
