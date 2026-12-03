//! One read-only capacity survey for economic and production planning.
//! A second facility needs observed workload, a native speed/slot benefit
//! and money to operate it, not just an absolute cash threshold.
use std::collections::{BTreeMap,VecDeque};
use crate::rules::{object_type::{FactoryType,ObjectCategory,ObjectType},ruleset::RuleSet};
use crate::sim::{control::observation::Observation,intern::InternedId,
    production::{CanBuild,ProductionCategory,PRODUCTION_STEPS}};
use super::{AssistBrain,build,census::{Census,Slot},plan::Budget,advance::cell_distance};

const SAMPLE:u64=30;
const WINDOW:u64=600;
const MIN_EVIDENCE:u64=300;

#[derive(Debug,Default,Clone,Copy)]
pub(super) struct Demand {
    pub(super) refineries:usize,
    pub(super) barracks:usize,
    pub(super) weapons:usize,
    pub(super) repair:usize,
    pub(super) aircraft:usize,
    pub(super) infantry_floor:usize,
    pub(super) infantry_ceiling:usize,
}

#[derive(Debug,Clone,Copy)]
struct Sample {
    at:u64,
    active:bool,
    product:Option<InternedId>,
    entity:Option<u64>,
    progress:u16,
}

#[derive(Debug,Default)]
struct LineWork { samples:VecDeque<Sample> }

impl LineWork {
    fn observe(&mut self,s:Sample) {
        if self.samples.back().is_some_and(|last|s.at.saturating_sub(last.at)>SAMPLE*2) {
            self.samples.clear();
        }
        self.samples.push_back(s);
        while self.samples.front().is_some_and(|old|s.at.saturating_sub(old.at)>WINDOW) {
            self.samples.pop_front();
        }
    }
    fn workload(&self)->(u64,u64,u32) {
        let Some(first)=self.samples.front() else{return (0,0,0);};
        let mut prev=*first;
        let mut busy=0u64;
        let mut progress=0u32;
        for s in self.samples.iter().skip(1) {
            if prev.active && s.active {
                busy=busy.saturating_add(s.at.saturating_sub(prev.at));
                if s.product==prev.product && s.entity==prev.entity {
                    progress=progress.saturating_add(u32::from(s.progress.saturating_sub(prev.progress)));
                }
            }
            prev=*s;
        }
        (prev.at.saturating_sub(first.at),busy,progress)
    }
    fn saturated(&self)->bool {
        let (elapsed,busy,progress)=self.workload();
        elapsed>=MIN_EVIDENCE && busy.saturating_mul(4)>=elapsed.saturating_mul(3)
            && progress>=2
    }
    fn representative(&self)->Option<InternedId> {
        self.samples.iter().rev().find(|s|s.active).and_then(|s|s.product)
    }
}

#[derive(Debug,Default)]
pub(super) struct Survey {
    last:Option<u64>,
    infantry:LineWork,
    vehicle:LineWork,
    repair_load:VecDeque<(u64,usize)>,
    bay_load:VecDeque<(u64,usize)>,
    air_load:VecDeque<(u64,usize)>,
    spent:VecDeque<(u64,i32)>,
    pub(super) matchup:super::composition::MatchupSurvey,
}

fn line_sample(obs:&Observation<'_>,rules:&RuleSet,category:ProductionCategory)->Sample {
    let line=obs.factory_line(category);
    let product=line.as_ref().and_then(|l|l.product);
    let progress=product.and_then(|id|obs.production_progress(rules,id)).unwrap_or(0);
    Sample{at:obs.tick(),active:line.as_ref().is_some_and(|l|
        l.product.is_some()&&!l.suspended&&progress<PRODUCTION_STEPS),
        product,entity:line.and_then(|l|l.product_entity),progress}
}

fn sample_load(samples:&mut VecDeque<(u64,usize)>,now:u64,count:usize) {
    if samples.back().is_some_and(|(at,_)|now.saturating_sub(*at)>SAMPLE*2){samples.clear();}
    samples.push_back((now,count));
    while samples.front().is_some_and(|(at,_)|now.saturating_sub(*at)>WINDOW){
        samples.pop_front();
    }
}

fn sustained(samples:&VecDeque<(u64,usize)>,threshold:usize)->bool {
    let Some(&(first,_))=samples.front() else{return false;};
    let Some(&(last,_))=samples.back() else{return false;};
    last.saturating_sub(first)>=MIN_EVIDENCE
        && samples.iter().filter(|(_,n)|*n>=threshold).count()*3>=samples.len()*2
        && samples.back().is_some_and(|(_,n)|*n>=threshold)
}

fn legal(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,id:InternedId)->bool {
    obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty)
        && !obs.in_production(rules,id)&&obs.cost_of(rules,ty)>0
}

fn running_cost(before:i32,after:i32,unit_price:i32)->Option<i64> {
    if before<=0||after<=0||unit_price<=0||after>=before{return None;}
    // No benefit once native step rate is at its minimum; a negligible
    // improvement should not consume a construction slot or crowd the base.
    if i64::from(before-after)*10<i64::from(before){return None;}
    Some(i64::from(unit_price)*900/i64::from(after)
        -i64::from(unit_price)*900/i64::from(before))
}

fn funded_capacity(free:i32,price:i32,unit:i32,extra:i64,burn:i32,income:Option<i32>)->bool {
    if price<=0||unit<=0{return false;}
    // Preserve one actual next product and two minutes of projected
    // unfunded extra operations. Forecasts are never spendable money.
    let deficit=(i64::from(burn.max(0))+extra-i64::from(income.unwrap_or(0).max(0))).max(0);
    i64::from(free)>=i64::from(price)+i64::from(unit)+deficit.saturating_mul(2)
}

fn productive_factory(work:&LineWork,rules:&RuleSet,obs:&Observation<'_>,
    budget:&Budget,burn:i32,plant:Option<(&ObjectType,InternedId)>)->bool {
    if !work.saturated(){return false;}
    let Some((plant,id))=plant.filter(|(ty,id)|legal(rules,obs,ty,*id)) else{return false;};
    let Some(unit)=work.representative().and_then(|id|obs.object_type(rules,id))else{return false;};
    let (before,after)=obs.extra_factory_duration(rules,unit);
    let unit_price=obs.cost_of(rules,unit);
    running_cost(before,after,unit_price).is_some_and(|extra|
        funded_capacity(budget.free,obs.cost_of(rules,plant),unit_price,extra,burn,budget.income))
}

fn count_live(census:&Census,rules:&RuleSet,obs:&Observation<'_>,
    pred:impl Fn(&ObjectType)->bool)->usize {
    census.units.iter().filter(|u|u.slot==Slot::Building&&u.orderable
        && u.health_permille>0&&obs.object_type(rules,u.type_id).is_some_and(&pred)).count()
}

fn miner_queue(census:&Census,rules:&RuleSet,obs:&Observation<'_>)->usize {
    let mut returning:BTreeMap<u64,usize>=BTreeMap::new();
    for u in census.units.iter().filter(|u|u.traits.harvester&&u.orderable) {
        if obs.miner_cargo_bales(u.entity_id).unwrap_or(0)==0{continue;}
        let Some(bay)=obs.own_destination_object(u.entity_id) else{continue;};
        if !obs.owns_object(bay)||!obs.entity_type(rules,bay).is_some_and(|ty|ty.resource_destination){continue;}
        if obs.observed_object_cell(bay).is_some_and(|cell|cell_distance(cell,u.cell)<=7) {
            *returning.entry(bay).or_default()+=1;
        }
    }
    returning.values().map(|n|n.saturating_sub(1)).sum()
}

pub(super) fn air_capacity(rules:&RuleSet,obs:&Observation<'_>)->(usize,usize) {
    let mut pads=0usize;
    let mut stock=0usize;
    for e in obs.own_entities().filter(|e|e.health>0) {
        let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
        if ty.category==ObjectCategory::Aircraft&&ty.airport_bound{stock+=1;}
        if ty.factory_type()==Some(FactoryType::AircraftType)&&e.orderable
            && !obs.building_under_construction(e.entity_id){
            pads=pads.saturating_add(ty.number_of_docks.max(0) as usize);
        }
    }
    (pads,stock)
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,budget:&Budget) {
    let now=obs.tick();
    if brain.investment.last.is_some_and(|at|now.saturating_sub(at)<SAMPLE){return;}
    let mut s=std::mem::take(&mut brain.investment);
    if s.last.is_some_and(|at|now.saturating_sub(at)>SAMPLE*2){s=Survey::default();}
    s.last=Some(now);
    s.infantry.observe(line_sample(obs,rules,ProductionCategory::Infantry));
    s.vehicle.observe(line_sample(obs,rules,ProductionCategory::Vehicle));
    s.spent.push_back((now,obs.spent_credits()));
    while s.spent.front().is_some_and(|(at,_)|now.saturating_sub(*at)>WINDOW){s.spent.pop_front();}
    let burn=s.spent.front().zip(s.spent.back()).map_or(0,|(&(at,old),&(_,new))|
        (i64::from(new.saturating_sub(old).max(0))*900/
            i64::try_from(now.saturating_sub(at).max(1)).unwrap_or(i64::MAX))
            .min(i64::from(i32::MAX)) as i32);
    let census=&brain.census;
    let bays=census.refineries;
    let infantry=build::count_in(obs,rules,census,&rules.build_barracks_types);
    let vehicles=build::count_in(obs,rules,census,&rules.build_weapons_types);
    let repairs=census.repair_sites.len();
    let airports=count_live(census,rules,obs,|ty|ty.factory_type()==Some(FactoryType::AircraftType));
    let mut d=Demand{refineries:bays.max(1),barracks:infantry.max(1),
        weapons:vehicles.max(1),repair:repairs.max(1),aircraft:airports.max(1),
        ..Demand::default()};
    super::composition::refresh_matchup(&mut s.matchup,brain,rules,obs,budget.income);
    (d.infantry_floor,d.infantry_ceiling)=s.matchup.mix.unwrap_or((40,55));
    let queued=miner_queue(census,rules,obs);
    sample_load(&mut s.bay_load,now,queued);
    let damaged=census.units.iter().filter(|u|u.slot==Slot::Vehicle&&!u.hand
        &&u.traits.combat&&u.health_permille>0&&u.health_permille<700
        &&(obs.own_repair_service(rules,u.entity_id)
            ||(u.controllable()&&census.repair_sites.iter().any(|(cell,_)|cell_distance(*cell,u.cell)<=16)))
        && obs.object_type(rules,u.type_id).is_some_and(|ty|
            !ty.naval&&!ty.jumpjet&&!ty.balloon_hover
                &&ty.movement_zone!=crate::rules::locomotor_type::MovementZone::Fly)).count();
    sample_load(&mut s.repair_load,now,damaged);
    let (pads,planes)=air_capacity(rules,obs);
    sample_load(&mut s.air_load,now,usize::from(pads>0&&planes>=pads));
    // Actual production lines are busy, not just rich. Stop expansion
    // immediately if the underlying economy or military screen is missing.
    let operating=bays>0&&census.harvesters>0&&infantry>0&&vehicles>0
        && !brain.director.under_attack_now()&&!brain.director.recovering_income()
        &&!brain.director.recovering_under_fire()&&!brain.mobilization.active()
        &&!obs.power_blackout_active()&&!super::plan::power_short(rules,obs,census);
    if operating {
        // Higher opponent counts do not imply a raid. They only raise the
        // cash cushion for OPTIONAL new capacity, using the price of our
        // own legal line unit. Critical recovery spending is not altered.
        let profile=super::doctrine::theater_profile(obs.is_campaign(),census.enemy_houses);
        let line_price=super::economy::line_vehicle_floor(rules,obs).unwrap_or(0);
        let funds=budget.reserving(brain.quality_reserve)
            .reserving(profile.capacity_reserve(line_price));
        if productive_factory(&s.infantry,rules,obs,&funds,burn,
            build::first_buildable(rules,obs,&rules.build_barracks_types)){
            d.barracks=infantry.saturating_add(1);
        }
        if productive_factory(&s.vehicle,rules,obs,&funds,burn,
            build::first_buildable(rules,obs,&rules.build_weapons_types)){
            d.weapons=vehicles.saturating_add(1);
        }
        let ore=census.ore_targets.is_some_and(|t|t.refineries>bays);
        // A rich ore survey is only the potential demand. Require a
        // real unloading bottleneck or a lengthy observed local haul with
        // the existing fleet already close to servicing its current bays.
        let long_haul=brain.ore_scan.as_ref().is_some_and(|survey|survey.mean_distance>=14)
            &&census.harvesters>=bays.saturating_mul(super::ore::HARVESTERS_PER_BAY);
        let paid_bay=build::first_buildable(rules,obs,&rules.build_refinery_types)
            .is_some_and(|(ty,id)|legal(rules,obs,ty,id)
                &&budget.free>=obs.cost_of(rules,ty).saturating_add(line_price.saturating_mul(2)));
        if ore&&census.harvesters>=bays.saturating_mul(2)
            &&(sustained(&s.bay_load,1)||long_haul)
            &&(budget.income.is_some_and(|rate|rate>0)||paid_bay) {
            d.refineries=bays.saturating_add(1);
        }
        if repairs>0&&sustained(&s.repair_load,repairs.saturating_add(1)){
            if build::unit_repair_building(rules,obs).is_some_and(|(ty,id)|
                legal(rules,obs,ty,id)&&funds.free>=obs.cost_of(rules,ty)){
                d.repair=repairs.saturating_add(1);
            }
        }
        if airports>0&&sustained(&s.air_load,1)
            &&brain.safety.air_capacity_due(now)
            && (census.enemies.len()>0||census.enemy_structures>0) {
            let plant=build::class_types(rules,obs,ObjectCategory::Building)
                .filter(|(ty,id)|ty.factory_type()==Some(FactoryType::AircraftType)
                    &&ty.number_of_docks>0&&legal(rules,obs,ty,*id))
                .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id));
            // A full airport may natively refuse another plane right now.
            // Price an actually owned airport-bound combat aircraft instead
            // of interpreting that capacity refusal as lack of demand.
            let plane=obs.own_entities().filter(|e|e.health>0)
                .filter_map(|e|obs.object_type(rules,e.type_id))
                .filter(|ty|ty.category==ObjectCategory::Aircraft&&ty.airport_bound
                    &&super::orders::is_combat_unit(rules,ty)&&obs.cost_of(rules,ty)>0)
                .map(|ty|obs.cost_of(rules,ty)).min();
            if plant.zip(plane).is_some_and(|((ty,_),price)|
                funded_capacity(funds.free,obs.cost_of(rules,ty),price,0,burn,funds.income)){
                d.aircraft=airports.saturating_add(1);
            }
        }
    }
    if now%600==0 {
        log::info!("auto play: stable_u12_capacity tick={now} infantry={:?} vehicle={:?} bay_wait={queued} wounded={damaged} pads={pads} planes={planes} burn={burn} demand={d:?}",
            s.infantry.workload(),s.vehicle.workload());
    }
    brain.census.investment=d;
    brain.investment=s;
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn cash_without_work_is_not_factory_demand() {
        let mut line=LineWork::default();
        for at in (0..=600).step_by(30) {
            line.observe(Sample{at,active:false,product:None,entity:None,progress:0});
        }
        assert!(!line.saturated());
    }
    #[test]
    fn progressing_work_is_distinguished_from_a_stalled_queue() {
        let mut line=LineWork::default();
        for at in (0..=600).step_by(30) {
            line.observe(Sample{at,active:true,product:None,entity:Some(1),progress:5});
        }
        assert!(!line.saturated());
        for at in (630..=1230).step_by(30) {
            line.observe(Sample{at,active:true,product:None,entity:Some(1),progress:((at-630)/30) as u16});
        }
        assert!(line.saturated());
    }
    #[test]
    fn extra_factory_must_have_real_speedup_and_operating_money() {
        assert_eq!(running_cost(540,540,900),None);
        assert_eq!(running_cost(540,520,900),None);
        assert_eq!(running_cost(540,270,900),Some(1500));
        assert!(!funded_capacity(3000,2000,900,1500,1000,Some(1000)));
        assert!(funded_capacity(6000,2000,900,1500,1000,Some(1000)));
    }
    #[test]
    fn transient_service_queue_is_not_sustained_demand() {
        let mut q=VecDeque::new();
        for at in (0..=600).step_by(30){sample_load(&mut q,at,usize::from(at==600));}
        assert!(!sustained(&q,1));
        for at in (630..=1230).step_by(30){sample_load(&mut q,at,2);}
        assert!(sustained(&q,2));
    }
}
