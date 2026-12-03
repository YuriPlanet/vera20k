//! Shared superweapon area evaluation and observed force handoff.
//! No artificial damage, ownership, invulnerability or teleport operation.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{SuperWeaponKind,SuperWeaponType};
use crate::sim::control::{brain::Outbox,observation::{Observation,SuperAreaActor,EnemyEntity}};
use crate::sim::intern::InternedId;
use super::{AssistBrain,census::{Unit,Slot},orders};
use super::advance::{cell_distance,ordinary};

type Cell=(u16,u16);
type Offset=(i32,i32);
type Charge=(bool,bool,bool,i32,usize);

fn rectangle(width:i32,height:i32)->Vec<Offset> {
    (-height/2..-height/2+height).flat_map(|dy|
        (-width/2..-width/2+width).map(move |dx|(dx,dy))).collect()
}

fn translated(cell:Cell,dx:i32,dy:i32)->Option<Cell>{
    Some((u16::try_from(i32::from(cell.0)+dx).ok()?,
        u16::try_from(i32::from(cell.1)+dy).ok()?))
}

fn includes(center:Cell,cell:Cell,offsets:&[Offset])->bool {
    offsets.contains(&(i32::from(cell.0)-i32::from(center.0),
        i32::from(cell.1)-i32::from(center.1)))
}

/// Use native stock 3x3 and CellSpread for the two distinct effect shapes.
/// Custom Ares geometry follows its rectangle/spread/radius interpretation.
/// Unusually large/unbounded shapes are intentionally not auto-fired by this
/// bounded local planner; do not silently truncate their actual effect.
fn footprint(rules:&RuleSet,sw:&SuperWeaponType)->Option<Vec<Offset>> {
    let dom=sw.kind==SuperWeaponKind::PsychicDominator;
    let stock=if dom {((if rules.ares_form(){rules.general.dominator_capture_range.max(0)}
        else{rules.general.dominator_capture_range.clamp(0,10)}) as f32,0)}
        else{(3.0,3)};
    let (width,height)=if rules.ares_form(){
        let range=rules.super_weapon_metadata(&sw.id)?.launch().range();
        if range.0<0.0&&range.1<0{stock}else{range}
    }else{stock};
    if !width.is_finite()||width<0.0||width>32.0||height>32{return None;}
    if height>0 && width as i32>0{return Some(rectangle(width as i32,height));}
    if dom {
        if rules.ares_form()&&width as i32==0{return None;}
        let cells:BTreeSet<_>=crate::sim::combat::cell_spread::sweep(width as usize).iter()
            .map(|&(x,y)|(i32::from(x),i32::from(y))).collect();
        return Some(cells.into_iter().collect());
    }
    let r=width.ceil() as i32;
    Some((-r..=r).flat_map(|dy|(-r..=r).filter_map(move |dx|
        ((dx*dx+dy*dy) as f32<=width*width).then_some((dx,dy)))).collect())
}

#[derive(Debug,Clone,Copy,Default)]
struct Score {
    value:i64,
    count:usize,
    risk:i64,
    forbidden:bool,
}
impl Score {
    fn net(self)->i64 {self.value.saturating_sub(self.risk)}
}

/// Invert the effect offsets for *each* eligible actor. Candidate centers
/// include empty cells, so an eight-tank ring can choose its empty center.
fn add_coverage(scores:&mut BTreeMap<Cell,Score>,cell:Cell,offsets:&[Offset],value:i64) {
    if value<=0{return;}
    for &(dx,dy) in offsets {
        if let Some(center)=translated(cell,-dx,-dy) {
            let s=scores.entry(center).or_default();
            s.value=s.value.saturating_add(value);
            s.count+=1;
        }
    }
}
fn add_risk(scores:&mut BTreeMap<Cell,Score>,cell:Cell,offsets:&[Offset],
    risk:i64,forbidden:bool)
{
    for &(dx,dy) in offsets {
        if let Some(s)=translated(cell,-dx,-dy).and_then(|p|scores.get_mut(&p)) {
            s.risk=s.risk.saturating_add(risk.max(0));
            s.forbidden|=forbidden;
        }
    }
}
fn ranked(scores:BTreeMap<Cell,Score>)->Vec<(Cell,Score)> {
    let mut rows:Vec<_>=scores.into_iter().filter(|(_,s)|!s.forbidden&&s.net()>0).collect();
    rows.sort_unstable_by_key(|(cell,s)|(std::cmp::Reverse(s.net()),
        std::cmp::Reverse(s.count),*cell));
    rows
}

fn value(rules:&RuleSet,obs:&Observation<'_>,row:&SuperAreaActor)->i64 {
    obs.object_type(rules,row.type_id).map_or(100,|ty|{
        let price=i64::from(if row.own{obs.cost_of(rules,ty)}else{ty.cost}.max(100));
        let hp=i64::from(row.hp.max(1).min(ty.strength.max(1)));
        // Keep some acquisition value even for a wounded valuable hull.
        price.saturating_mul(50+50*hp/i64::from(ty.strength.max(1)))/100
    })
}

fn select(rules:&RuleSet,obs:&Observation<'_>,sw:&SuperWeaponType,scores:BTreeMap<Cell,Score>)
    ->Option<Cell>
{
    let id=obs.type_id(&sw.id)?;
    ranked(scores).into_iter().find_map(|(at,score)|{
        (obs.is_cell_visible(at.0,at.1)&&obs.super_target_admits(rules,id,at))
            .then(||{
                log::info!("auto play: stable_u10_super_area tick={} type={} cell={at:?} score={} coverage={}",
                    obs.tick(),sw.id,score.net(),score.count);
                at
            })
    })
}

fn affected_foundation(rules:&RuleSet,obs:&Observation<'_>,row:&SuperAreaActor)->Vec<Cell> {
    let (w,h)=obs.object_type(rules,row.type_id)
        .map_or((1,1),|ty|if ty.category==ObjectCategory::Building{ty.foundation.dimensions()}else{(1,1)});
    (0..i32::from(h.max(1))).flat_map(|dy|
        (0..i32::from(w.max(1))).filter_map(move |dx|translated(row.cell,dx,dy))).collect()
}

/// Native Dominator applies damage first, then capture. Estimate both,
/// with a capture worth both denying the enemy a hull and acquiring one.
/// Never count immune, unobserved or friendly actors as acquisitions.
pub(super) fn dominator_cell(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType)->Option<Cell>
{
    let offsets=footprint(rules,sw)?;
    let (damage,warhead)=if rules.ares_form(){
        let launch=rules.super_weapon_metadata(&sw.id)?.launch();
        (launch.damage().unwrap_or(rules.general.dominator_damage),
            launch.warhead().unwrap_or(Some(rules.general.dominator_warhead.as_str())))
    }else{(rules.general.dominator_damage,Some(rules.general.dominator_warhead.as_str()))};
    let head=warhead.and_then(|name|rules.warhead(name));
    if damage>0 && head.is_some_and(|wh| !wh.cell_spread_f64.is_finite() || wh.cell_spread_f64>32.0) {
        return None;
    }
    let radius=if damage>0 {
        head.map_or(0,|wh|wh.cell_spread_f64.ceil().clamp(0.0,32.0) as i32+1)
    }else{0};
    // Conservative square for collateral; native capture geometry is exact
    // for a unit's observed cell, not a damage guarantee.
    let blast=rectangle(radius*2+1,radius*2+1);
    let rows=obs.super_area_actors(rules);
    let mut protected=BTreeSet::new();
    for row in &rows {
        if obs.object_type(rules,row.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building)
            && (orders::protected_neutral(rules,obs,row.id)
                || (row.hostile && orders::active_capture_prize(brain,rules,obs,
                    EnemyEntity{entity_id:row.id,type_id:row.type_id,cell:row.cell})))
        {protected.insert(row.id);}
    }
    let mut scores:BTreeMap<Cell,Score>=BTreeMap::new();
    for row in rows.iter().filter(|r|r.hostile&&!r.invulnerable&&!protected.contains(&r.id)) {
        let Some(ty)=obs.object_type(rules,row.type_id) else{continue;};
        if row.ground&&obs.super_capture_eligible(rules,sw,row.id){
            let price=value(rules,obs,row);
            let combat=orders::is_combat_unit(rules,ty);
            // Native area damage happens before permanent capture. Rank
            // each center separately: edge units need not take center damage.
            for &(dx,dy) in &offsets{
                let Some(center)=translated(row.cell,-dx,-dy)else{continue;};
                let fatal=damage>0&&head.is_some_and(|wh|{
                    let mult=f64::from_bits(wh.interaction(ty.armor_id()).multiplier().bits());
                    let d=(f64::from(dx*dx+dy*dy)).sqrt();
                    let spread=wh.cell_spread_f64;
                    let falloff=if d==0.0{1.0}else if spread>0.0&&d<=spread{
                        1.0+(wh.percent_at_max_f64-1.0)*(d/spread)
                    }else{0.0};
                    mult.is_finite()&&falloff.is_finite()&&mult>0.0
                        &&f64::from(damage)*mult*falloff.max(0.0)>=f64::from(row.hp)
                });
                let gain=price*if fatal{1}else if combat{5}else{2};
                let s=scores.entry(center).or_default();
                s.value=s.value.saturating_add(gain);s.count+=1;
            }
        }
        if ty.category==ObjectCategory::Building && !ty.immune && damage>0 {
            if let Some(name)=warhead {
                if let Some(predicted)=obs.visible_strike_building_damage(rules,row.id,damage,name) {
                    if predicted>0 {
                        let base=value(rules,obs,row);
                        let priority=if ty.is_base_defense||ty.power>0||ty.factory_type().is_some(){2}else{1};
                        let score=base*priority*i64::from(predicted.min(row.hp))/i64::from(row.hp.max(1));
                        add_coverage(&mut scores,row.cell,&[(0,0)],score);
                        // Neighbour damage is a discounted estimate, never
                        // multiple promised direct hits.
                        if radius>0 {add_coverage(&mut scores,row.cell,&blast,score/5);}
                    }
                }
            }
        }
    }
    for row in &rows {
        let is_prize=protected.contains(&row.id);
        if row.hostile&&!is_prize{continue;}
        // Stock capture is not an enemy-only house filter. Do not take
        // allied/passive units, even when Ares permits that configuration.
        if !row.own&&obs.super_capture_eligible(rules,sw,row.id) {
            add_risk(&mut scores,row.cell,&offsets,0,true);
        }
        if damage<=0||head.is_none()||row.invulnerable{continue;}
        let critical=is_prize||obs.object_type(rules,row.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building||ty.engineer||ty.resource_gatherer);
        for at in affected_foundation(rules,obs,row) {
            add_risk(&mut scores,at,&blast,value(rules,obs,row)*3,critical||!row.own);
        }
    }
    select(rules,obs,sw,scores)
}

/// Estimate the *local combat value protected*, not the cost of an arbitrary
/// isolated tank. Native stock IC is a 3x3 area and can kill organics, even
/// friendly infantry. Ares masks and blackout settings are honored.
pub(super) fn curtain_cell(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType)->Option<Cell>
{
    if rules.ares_form() && rules.super_weapon_metadata(&sw.id)?
        .launch().protect_power_outage().unwrap_or(0)>0 {return None;}
    let offsets=footprint(rules,sw)?;
    let rows=obs.super_area_actors(rules);
    let by_id:BTreeMap<_,_>=rows.iter().map(|r|(r.id,r)).collect();
    let mut scores=BTreeMap::new();
    for u in brain.census.units.iter().filter(|u|u.controllable()&&!u.in_service()
        && u.traits.combat&&!u.traits.harvester&&!u.traits.yard_maker&&!u.traits.carries
        && u.slot==Slot::Vehicle)
    {
        let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
        let Some(row)=by_id.get(&u.entity_id).copied() else{continue;};
        if ty.organic||row.invulnerable||!row.ground||!obs.super_affected(rules,sw,u.entity_id)
            || obs.own_warp_in_progress(u.entity_id) {continue;}
        let incoming=obs.incoming_shots(u.entity_id)
            .fold(0i64,|v,s|v.saturating_add(i64::from(s.damage.max(0))));
        let mut threat=0u64;
        let mut attack=false;
        for e in obs.visible_threat_candidates(rules,u.cell) {
            if !obs.naval_contact_visible(e.entity_id){continue;}
            if obs.attack_target(u.entity_id)==Some(e.entity_id)
                && obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
                && cell_distance(e.cell,u.cell)<=super::tactics::actor_reach(rules,obs,u.entity_id)+6
            {attack=true;}
            if obs.can_hurt(rules,e.entity_id,u.entity_id)
                && cell_distance(e.cell,u.cell)<=super::tactics::actor_reach(rules,obs,e.entity_id)+4
            {
                threat=threat.saturating_add(obs.fire_estimate(rules,e.entity_id,u.entity_id).output90_milli);
                if obs.attack_target(e.entity_id)==Some(u.entity_id){threat=threat.max(1);}
            }
        }
        if incoming<=0&&threat==0&&!attack{continue;}
        let price=value(rules,obs,row);
        let urgency=if incoming>=i64::from(row.hp){4}else if incoming>0||threat>0{2}else{1};
        add_coverage(&mut scores,u.cell,&offsets,price*urgency+i64::from(u.points.max(0)));
    }
    for row in &rows {
        if !row.ground || !obs.super_affected(rules,sw,row.id){continue;}
        let Some(ty)=obs.object_type(rules,row.type_id) else{continue;};
        let organic=ty.organic||ty.category==ObjectCategory::Infantry;
        // Do not use a protection power as an organic-kill exploit or
        // protect an opponent; avoid every non-own affected combat actor.
        let forbidden=!row.own||organic||obs.owned_by_hand(row.id);
        if forbidden {
            for at in affected_foundation(rules,obs,row) {
                add_risk(&mut scores,at,&offsets,0,true);
            }
        }
    }
    select(rules,obs,sw,scores)
}

pub(super) fn genetic_cell(rules:&RuleSet,obs:&Observation<'_>,sw:&SuperWeaponType)->Option<Cell> {
    // Explosion mutation is a different damage receiver and needs its own
    // model. Do not mistake a huge modded explosion for safe 3x3 conversion.
    let explosion=if rules.ares_form(){rules.super_weapon_metadata(&sw.id)?
        .launch().mutate().explosion.unwrap_or(rules.general.mutate_explosion)}
        else{rules.general.mutate_explosion};
    if explosion{return None;}
    let warhead=if rules.ares_form(){
        rules.super_weapon_metadata(&sw.id)?.launch().warhead().flatten()
            .unwrap_or(rules.general.mutate_warhead.as_str())
    }else{rules.general.mutate_warhead.as_str()};
    // Native mutation death kind; a modded arbitrary damage warhead is
    // not evidence of conversion.
    if rules.warhead(warhead).is_none_or(|wh|wh.inf_death!=9){return None;}
    let offsets=footprint(rules,sw)?;
    let rows=obs.super_area_actors(rules);
    let mut scores=BTreeMap::new();
    for row in rows.iter().filter(|r|r.ground&&!r.invulnerable&&obs.super_affected(rules,sw,r.id)) {
        let Some(ty)=obs.object_type(rules,row.type_id) else{continue;};
        if ty.category!=ObjectCategory::Infantry||ty.immune{continue;}
        if rules.ares_form(){
            let mutate=rules.super_weapon_metadata(&sw.id)?.launch().mutate();
            if ty.cyborg&&mutate.ignore_cyborg||ty.not_human&&mutate.ignore_not_human{continue;}
        }
        if row.hostile{add_coverage(&mut scores,row.cell,&offsets,value(rules,obs,row)*2);}
    }
    for row in rows.iter().filter(|r|!r.hostile&&r.ground&&obs.super_affected(rules,sw,r.id)) {
        if obs.object_type(rules,row.type_id).is_some_and(|ty|ty.category==ObjectCategory::Infantry) {
            add_risk(&mut scores,row.cell,&offsets,0,true);
        }
    }
    // A real positive payoff threshold, not a fixed "3 soldiers" count.
    scores.retain(|_,s|s.net()>=600);
    select(rules,obs,sw,scores)
}

#[derive(Debug,Clone)]
pub(super) struct ChronoPlan {
    pub source:Cell,
    pub destination:Cell,
    pub target:u64,
    pub members:Vec<(u64,Cell)>,
}

#[derive(Debug)]
struct Muster {
    source_type:InternedId,
    kind:SuperWeaponKind,
    center:Cell,
    slots:BTreeMap<u64,Cell>,
    best:i32,
    progress:u64,
    charge_eta:u64,
}

const STRIKE_NO_PROGRESS:u64=900;

#[derive(Debug,Clone,Copy)]
struct StrikeProgress {
    last_cell:Cell,
    progress_cell:Cell,
    last_rearm:Option<i32>,
    last_ammo:Option<i32>,
    progress:u64,
}

impl StrikeProgress {
    fn new(now:u64,cell:Cell,rearm:Option<i32>,ammo:Option<i32>)->Self {
        Self{last_cell:cell,progress_cell:cell,last_rearm:rearm,last_ammo:ammo,progress:now}
    }

    fn sample(&mut self,now:u64,cell:Cell,objective:Cell,
        rearm:Option<i32>,ammo:Option<i32>,native_target_matches:bool)->bool {
        // Compare both positions to the SAME currently observed objective.
        // A changing enemy coordinate or one-cell pivot is not real travel.
        let advance=cell!=self.last_cell
            &&cell_distance(cell,objective)<cell_distance(self.last_cell,objective)
            &&cell_distance(cell,self.progress_cell)>=3;
        let fired=native_target_matches
            &&(rearm.zip(self.last_rearm).is_some_and(|(a,b)|a>b)
                ||ammo.zip(self.last_ammo).is_some_and(|(a,b)|a>=0&&b>=0&&a<b));
        if advance||fired {
            self.progress=now;
            self.progress_cell=cell;
        }
        self.last_cell=cell;
        self.last_rearm=rearm;
        self.last_ammo=ammo;
        now.saturating_sub(self.progress)>=STRIKE_NO_PROGRESS
    }
}

#[derive(Debug)]
struct StrikeGroup {
    target:u64,
    cell:Cell,
    members:BTreeSet<u64>,
    best:BTreeMap<u64,i32>,
    hp:Option<i32>,
    progress:u64,
    protected:BTreeSet<u64>,
    origins:BTreeMap<u64,Cell>,
    // Non-protected members only. Iron Curtain still uses its existing
    // protection/withdrawal contract and is never released by this clock.
    watch:BTreeMap<u64,StrikeProgress>,
}

#[derive(Debug,Clone,Copy)]
struct Withdrawal {
    post:Option<Cell>,
    best:i32,
    progress:u64,
}

#[derive(Debug,Clone,Copy)]
struct ExpectedWarp {
    target:u64,
    objective:Cell,
    from:Cell,
    landing:Cell,
    until:u64,
}

// A native warp latch is preferred. A missed short latch may also be
// corroborated by a discontinuous jump to the planned landing region.
fn warp_jump(from:Cell,landing:Cell,previous:Cell,current:Cell)->bool{
    cell_distance(from,current)>2&&cell_distance(landing,current)<=4
        &&cell_distance(previous,current)>12
}

fn protected_budget(duration:u64,travel:u64,combat:u64)->bool{
    travel.saturating_mul(2).saturating_add(combat).saturating_add(90)<=duration
}

// Effective output is intentionally discounted, as in other local trade
// models. This is an estimate, not a native damage/route guarantee.
fn combat_ticks(hp:i32,output:u64)->Option<u64>{
    let effective=output.saturating_mul(65)/100;
    (hp>0&&effective>0).then(||(hp as u64).saturating_mul(90_000).div_ceil(effective))
}

/// Recompute the shared finish time after any member cannot afford the
/// approach, combat and exit. Removed participants cannot donate output.
fn sustainable_shield_group(hp:i32,mut budget:BTreeMap<u64,(u64,u64,u64)>)->BTreeSet<u64>{
    loop{
        let output=budget.values().map(|(fire,_,_)|*fire).fold(0u64,u64::saturating_add);
        let Some(finish)=combat_ticks(hp,output)else{return BTreeSet::new();};
        let before=budget.len();
        budget.retain(|_,(_,remaining,base)|*remaining>base.saturating_add(finish));
        if budget.len()==before{return budget.into_keys().collect();}
        if budget.is_empty(){return BTreeSet::new();}
    }
}

#[derive(Debug)]
struct CurtainReceipt {
    source_type:InternedId,
    target:u64,
    cell:Cell,
    before:BTreeMap<u64,u64>,
    at:u64,
}

fn muster_member(brain:&AssistBrain,id:u64)->bool{
    brain.super_ops.muster.as_ref().is_some_and(|m|m.slots.contains_key(&id))
}

pub(super) fn owns_strike_actor(brain:&AssistBrain,id:u64)->bool{
    muster_member(brain,id)
        ||brain.super_ops.expected.contains_key(&id)
        ||brain.super_ops.curtain.as_ref().is_some_and(|p|p.before.contains_key(&id))
        ||brain.chrono_trip.as_ref().is_some_and(|t|t.waiting_actor(id))
        ||brain.super_ops.withdrawals.contains_key(&id)
        ||brain.super_ops.strikes.values().any(|s|s.members.contains(&id))
}

pub(super) fn reserved_actors(brain:&AssistBrain)->impl Iterator<Item=u64>+'_ {
    brain.super_ops.muster.iter().flat_map(|m|m.slots.keys().copied())
        .chain(brain.super_ops.expected.keys().copied())
        .chain(brain.super_ops.curtain.iter().flat_map(|p|p.before.keys().copied()))
        .chain(brain.super_ops.strikes.values().flat_map(|s|s.members.iter().copied()))
        .chain(brain.super_ops.withdrawals.keys().copied())
}

fn muster_distance(brain:&AssistBrain,m:&Muster)->i32{
    m.slots.iter().map(|(id,post)|brain.census.unit(*id)
        .map_or(1000,|u|cell_distance(u.cell,*post))).fold(0,i32::saturating_add)
}

/// Prepare only when a real source is ready. The stock 3x3 supplies nine
/// distinct seats; the rule-defined footprint determines other capacities.
/// Do not steal a native service, active engagement or another specialty.
pub(super) fn prepare_muster(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    if !obs.forces_enabled()||!obs.abilities_enabled(){
        if brain.super_ops.muster.is_some(){release_muster(brain);}
        if !obs.forces_enabled(){
            brain.super_ops.strikes.clear();
            brain.super_ops.withdrawals.clear();
            brain.super_ops.protected_orders.clear();
            brain.super_ops.expected.clear();
            brain.super_ops.curtain=None;
        }
        return;
    }
    if brain.chrono_trip.is_some()||brain.super_ops.curtain.is_some()
        ||!brain.super_ops.expected.is_empty(){return;}
    if now%15!=0{return;}
    if brain.director.under_attack_now(){
        if brain.super_ops.muster.is_some(){release_muster(brain);}
        return;
    }
    let ready=obs.ready_super_weapons(rules);
    let eta=|id,sw:&SuperWeaponType|{
        if ready.contains(&id){Some(0)}
        else if !rules.ares()&&!rules.ares_form(){obs.own_super_eta(id,sw)}
        else{None}
    };
    if let Some(mut m)=brain.super_ops.muster.take(){
        let remaining=rules.super_weapon_order.iter().find_map(|name|
            (obs.type_id(name)==Some(m.source_type)).then(||rules.super_weapon(name)).flatten())
            .and_then(|sw|eta(m.source_type,sw));
        let valid=m.slots.len()>=2&&remaining.is_some_and(|t|t<=450)
            &&m.slots.keys().all(|id|
            brain.census.unit(*id).is_some_and(|u|u.controllable()&&!u.in_service()
                &&u.health_permille>=500&&!brain.safety.reserved(rules,obs,u))
                &&brain.tracked.tasks.get(*id).is_none());
        let distance=muster_distance(brain,&m);
        if distance<m.best{m.best=distance;m.progress=now;}
        if let Some(t)=remaining{
            if t<m.charge_eta&&distance==0{m.progress=now;}
            m.charge_eta=t;
        }
        if valid&&now.saturating_sub(m.progress)<900{
            brain.super_ops.muster=Some(m);return;
        }
        log::info!("auto play: stable_u20_muster_release tick={now} valid={valid} remaining={distance}");
        retire_muster_orders(brain,&m);
        brain.super_ops.muster_retry=now.saturating_add(180);
    }
    if now<brain.super_ops.muster_retry||now%90!=0{return;}
    // For now proactive curtain preparation uses the stock native 3x3
    // receiver only; Ares retains its existing effect-aware emergency path.
    let choices:Vec<_>=rules.super_weapon_order.iter().filter_map(|name|{
        let id=obs.type_id(name)?;
        let sw=rules.super_weapon(name)?;
        let legal=match sw.kind{
            SuperWeaponKind::ChronoSphere=>orders::chrono_partner(rules,name).is_some(),
            SuperWeaponKind::IronCurtain=>!rules.ares_form()&&!rules.ares(),
            _=>false,
        };
        let remaining=eta(id,sw)?;
        (remaining<=450&&legal&&(obs.super_weapons()||!sw.disableable_from_shell)
            &&sw.money_amount>=0).then_some((id,sw,remaining))
    }).collect();
    if choices.is_empty(){return;}
    let (source_type,sw,remaining)=choices[brain.super_ops.muster_cursor%choices.len()];
    brain.super_ops.muster_cursor=brain.super_ops.muster_cursor.wrapping_add(1);
    if !obs.visible_enemy_entities().any(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|ty|ty.category==ObjectCategory::Building
            &&(ty.is_base_defense||ty.factory_type().is_some()||ty.build_const_eligible()
                ||ty.resource_destination))){
        return;
    }
    let Some(offsets)=footprint(rules,sw).filter(|o|o.len()>=2&&o.len()<=25)else{return;};
    let available:Vec<_>=brain.census.units.iter().copied().filter(|u|
        stable_vehicle(brain,rules,obs,sw,u)&&brain.census.main_available(u)
        &&obs.attack_target(u.entity_id).is_none()&&obs.destination(u.entity_id).is_none()
        &&(ordinary::search_ready(brain,u.entity_id)
            ||brain.census.yard_cells.iter().any(|p|cell_distance(*p,u.cell)<=16))).collect();
    if available.len()<2{return;}
    let profile=super::doctrine::theater_profile(obs.is_campaign(),brain.census.enemy_houses);
    let ground=brain.census.units.iter().filter(|u|
        brain.census.main_available(u)
        &&super::census::ground_combatant(rules,obs,u)
        &&!u.traits.suicide&&!u.traits.scout&&!u.traits.captures).count();
    let loan_limit=profile.new_super_loan(ground,remaining==0).min(available.len());
    if loan_limit<2{return;}
    let rows=obs.super_area_actors(rules);
    let mut occupied:BTreeMap<Cell,Vec<u64>>=BTreeMap::new();
    for row in rows.iter().filter(|r|r.ground){
        for p in affected_foundation(rules,obs,row){occupied.entry(p).or_default().push(row.id);}
    }
    let by_id:BTreeMap<_,_>=available.iter().map(|u|(u.entity_id,*u)).collect();
    let mut candidates=BTreeMap::new();
    for u in &available{add_coverage(&mut candidates,u.cell,&offsets,1);}
    let mut centers=ranked(candidates);
    // Review dense centers plus a rotating suffix, once per plan attempt.
    let head=centers.len().min(4);
    let tail=centers.len()-head;
    if tail>0{centers[head..].rotate_left((now/90) as usize%tail);}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut envelopes=BTreeMap::new();
    let mut best:Option<((usize,i32,std::cmp::Reverse<i32>,std::cmp::Reverse<Cell>),Muster)>=None;
    for (center,_) in centers.into_iter().take(8){
        if remaining==0&&!obs.super_target_admits(rules,source_type,center){continue;}
        let Some(posts)=offsets.iter().map(|&(x,y)|translated(center,x,y)).collect::<Option<Vec<_>>>()
        else{continue;};
        if posts.iter().any(|p|!obs.is_cell_visible(p.0,p.1)||!obs.is_cell_in_playfield(p.0,p.1)
            ||!obs.is_ground_walkable(p.0,p.1)){continue;}
        let mut slots=BTreeMap::new();
        let mut empty=Vec::new();
        let mut blocked=false;
        for p in posts{
            match occupied.get(&p).map(Vec::as_slice).unwrap_or(&[]){
                []=>empty.push(p),
                [id] if by_id.contains_key(id)=>{slots.insert(*id,p);},
                _=>{blocked=true;break;}
            }
        }
        // Already affected bodies cannot be silently removed from a
        // native area effect. Reject an oversized source, then fill only
        // within the budget on another genuinely legal footprint.
        if blocked||slots.len()>loan_limit{continue;}
        for p in empty{
            if slots.len()>=loan_limit{break;}
            let mut eligible:Vec<_>=available.iter().filter(|u|!slots.contains_key(&u.entity_id)
                &&cell_distance(u.cell,center)<=24).collect();
            eligible.sort_by_key(|u|(cell_distance(u.cell,p),std::cmp::Reverse(u.points),u.entity_id));
            if let Some(u)=eligible.into_iter().find(|u|
                orders::reachable(rules,obs,u.entity_id,p)
                &&super::safety::safe_leg(envelopes.entry(u.entity_id).or_insert_with(||
                    super::safety::envelopes(rules,obs,u.entity_id,&visible,true)),u.cell,p,false)){
                slots.insert(u.entity_id,p);
            }
        }
        if slots.len()<2{continue;}
        let points=slots.keys().map(|id|by_id[id].points).fold(0,i32::saturating_add);
        let distance=slots.iter().map(|(id,p)|cell_distance(by_id[id].cell,*p)).fold(0,i32::saturating_add);
        if ground==2&&distance!=0{continue;}
        let rank=(slots.len(),points,std::cmp::Reverse(distance),std::cmp::Reverse(center));
        if best.as_ref().is_none_or(|(old,_)|rank>*old){
            if sw.kind==SuperWeaponKind::IronCurtain
                &&curtain_objective(brain,rules,obs,&slots,&visible,
                    rules.general.iron_curtain_duration.max(0) as u64).is_none(){continue;}
            // A legal source formation is not a useful Chronosphere mission.
            // Check the same *actual destination evaluation* used at launch
            // before claiming this army. At charge ETA > 0, the native source
            // click is not ready yet; its legality is checked at launch.
            // If the observed enemy/landing situation changes, the next plan
            // review may legitimately select a different objective.
            if sw.kind==SuperWeaponKind::ChronoSphere {
                let known:Vec<_>=visible.iter().copied().filter(|enemy|
                    obs.naval_contact_visible(enemy.entity_id)).collect();
                let members:Vec<_>=slots.iter().map(|(&id,&post)|(id,post)).collect();
                if select_chrono_landing(brain,rules,obs,sw,&rows,&known,center,
                    &members,remaining==0,true).is_none(){
                    log::debug!("auto play: u28_chrono_muster_deferred tick={now} source={center:?} reason=no-legal-useful-landing");
                    continue;
                }
            }
            // Reserve only near the charge's actual countdown, taking the
            // slowest member's travel estimate into account.
            let assemble=slots.iter().map(|(&id,&post)|{
                let u=by_id[&id];
                let speed=obs.entity_type(rules,id).map_or(1,|ty|ty.speed.max(1)) as u64;
                (cell_distance(u.cell,post).max(0) as u64).saturating_mul(150).div_ceil(speed)
            }).max().unwrap_or(0);
            if remaining>assemble.saturating_add(180){continue;}
            best=Some((rank,Muster{source_type,kind:sw.kind,center,slots,best:distance,
                progress:now,charge_eta:remaining}));
        }
    }
    if let Some((_,m))=best{
        for id in m.slots.keys(){
            brain.tracked.reset_actor(*id);
            brain.squads.release_actor(*id);
            ordinary::forget_actor(brain,*id);
            brain.census.exclusive.insert(*id);
            brain.census.unavailable.insert(*id);
        }
        log::info!("auto play: stable_u20_muster tick={now} center={:?} members={} capacity={} profile={profile:?} ground={ground} loan_limit={loan_limit}",m.center,m.slots.len(),offsets.len());
        brain.super_ops.muster=Some(m);
    }else{brain.super_ops.muster_retry=now.saturating_add(180);}
}

/// Reserve the formation through readiness; native legal moves are the
/// only way to fill its seats. Existing emergency orders take precedence.
pub(super) fn muster_orders(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    if brain.chrono_trip.is_some()||!brain.super_ops.expected.is_empty()
        ||brain.super_ops.curtain.is_some()||obs.tick()%15!=0{return;}
    let slots:Vec<_>=brain.super_ops.muster.iter().flat_map(|m|m.slots.iter()
        .map(|(&id,&p)|(id,p))).collect();
    for (id,post) in slots{
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        if out.ordered_this_frame(id)||brain.tracked.held(obs.tick(),id)
            ||!u.controllable()||u.in_service()||obs.destination(id)==Some(post){continue;}
        let goal=if u.cell==post{
            if obs.destination(id).is_none()&&obs.attack_target(id).is_none(){continue;}
            crate::sim::control::Goal::Stop
        }else{crate::sim::control::Goal::Move{cell:post}};
        let _=orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
            super::tracked::TrackedKind::Move,None,Some(post),goal);
    }
}


fn stable_vehicle(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType,u:&Unit)->bool
{
    u.slot==Slot::Vehicle&&u.controllable()&&!u.in_service()&&u.traits.combat
        && !u.traits.harvester&&!u.traits.yard_maker&&!u.traits.irreplaceable
        && !u.traits.carries&&!u.traits.suicide
        && u.health_permille>=500
        && (!brain.census.exclusive.contains(&u.entity_id)||muster_member(brain,u.entity_id))
        && !brain.tracked.held(obs.tick(),u.entity_id)
        && brain.tracked.tasks.get(u.entity_id).is_none()
        && !brain.joint_ops.reserves(u.entity_id)
        && !super::advance::siege_member(brain,obs.tick(),u.entity_id)
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && match sw.kind {
            SuperWeaponKind::ChronoSphere=>obs.own_chrono_eligible(rules,sw,u.entity_id),
            SuperWeaponKind::IronCurtain=>!rules.ares_form()&&!rules.ares()
                &&obs.own_invulnerability_left(u.entity_id)==0
                &&!obs.own_warp_in_progress(u.entity_id)&&obs.passengers(u.entity_id)==0
                &&obs.inside_transport(u.entity_id).is_none()
                &&obs.object_type(rules,u.type_id).is_some_and(|ty|
                    !ty.organic&&!ty.naval&&!ty.jumpjet&&!ty.balloon_hover),
            _=>false,
        }
}

fn travel_estimate(rules:&RuleSet,obs:&Observation<'_>,id:u64,from:Cell,to:Cell,target:u64)->u64{
    let speed=obs.entity_type(rules,id).map_or(1,|ty|ty.speed.max(1)) as u64;
    let reach=super::tactics::effective_reach_against(rules,obs,id,target).max(0);
    let gap=(cell_distance(from,to)-reach).max(0) as u64;
    gap.saturating_mul(150).div_ceil(speed)
}

fn curtain_objective(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    slots:&BTreeMap<u64,Cell>,visible:&[EnemyEntity],duration:u64)->Option<EnemyEntity>{
    if duration<=90{return None;}
    let guns:BTreeMap<_,_>=slots.keys().map(|&id|
        (id,super::safety::envelopes(rules,obs,id,visible,true))).collect();
    visible.iter().copied().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if !obs.visible_enemy_contains(e.entity_id)||obs.visible_enemy_invulnerable(e.entity_id)
            ||orders::active_capture_prize(brain,rules,obs,e)
            ||!(ty.is_base_defense||ty.factory_type().is_some()||ty.resource_destination
                ||ty.build_const_eligible()
                ||super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some()){
            return None;
        }
        let mut exposure=false;
        let mut longest=0;
        let mut output=0u64;
        for (&id,&at) in slots{
            let own=obs.entity_type(rules,id)?;
            if !obs.can_contribute_attack(rules,id,e.entity_id)
                ||!orders::building_approachable(obs,own.movement_zone,at,e.cell){return None;}
            let fire=obs.fire_estimate(rules,id,e.entity_id);
            if fire.uncertain||fire.output90_milli==0{return None;}
            output=output.saturating_add(fire.output90_milli);
            longest=longest.max(travel_estimate(rules,obs,id,at,e.cell,e.entity_id));
            // Do not consume a protective charge just to drive over empty
            // ground. An actual threatened approach must benefit.
            exposure|=!super::safety::safe_leg(&guns[&id],at,e.cell,false);
        }
        let combat=combat_ticks(obs.health(e.entity_id)?,output)?;
        if !exposure||!protected_budget(duration,longest,combat){return None;}
        Some((super::tactics::actor_control_reach(rules,obs,e.entity_id).is_none(),
            !ty.is_base_defense,
            longest,std::cmp::Reverse(ty.cost),e.entity_id,e))
    }).min_by_key(|(a,b,c,d,id,_)|(*a,*b,*c,*d,*id)).map(|(_,_,_,_,_,e)|e)
}

pub(super) fn preparing_curtain(brain:&AssistBrain,type_id:InternedId)->bool{
    brain.super_ops.muster.as_ref().is_some_and(|m|m.source_type==type_id
        &&m.kind==SuperWeaponKind::IronCurtain)
        ||brain.super_ops.curtain.as_ref().is_some_and(|p|p.source_type==type_id)
}

/// Exact occupied cells and native readiness are rechecked after arbitration.
pub(super) fn prepared_curtain(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType,out:&Outbox)->Option<(Cell,u64,Cell,Vec<u64>)>{
    let m=brain.super_ops.muster.as_ref().filter(|m|
        m.kind==SuperWeaponKind::IronCurtain&&obs.type_id(&sw.id)==Some(m.source_type))?;
    if !m.slots.iter().all(|(&id,&post)|brain.census.unit(id).is_some_and(|u|u.cell==post)
        &&obs.destination(id).is_none()&&obs.attack_target(id).is_none()){
        return None;
    }
    let offsets=footprint(rules,sw)?;
    let rows=obs.super_area_actors(rules);
    let mut actual=BTreeMap::new();
    for row in rows.iter().filter(|r|r.ground){
        let ty=obs.object_type(rules,row.type_id)?;
        if !affected_foundation(rules,obs,row).into_iter()
            .any(|p|includes(m.center,p,&offsets)){continue;}
        if !row.own||ty.organic||ty.category==ObjectCategory::Infantry
            ||ty.category==ObjectCategory::Building||obs.owned_by_hand(row.id){return None;}
        let u=brain.census.unit(row.id)?;
        if !stable_vehicle(brain,rules,obs,sw,u)||moving_order(out,row.id)
            ||obs.destination(row.id).is_some()||obs.attack_target(row.id).is_some(){return None;}
        actual.insert(row.id,row.cell);
    }
    if actual!=m.slots||actual.len()<2{return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let target=curtain_objective(brain,rules,obs,&m.slots,&visible,
        rules.general.iron_curtain_duration.max(0) as u64)?;
    Some((m.center,target.entity_id,target.cell,actual.keys().copied().collect()))
}

pub(super) fn expect_curtain(brain:&mut AssistBrain,obs:&Observation<'_>,
    source_type:InternedId,target:u64,cell:Cell,ids:Vec<u64>){
    brain.super_ops.curtain=Some(CurtainReceipt{source_type,target,cell,
        before:ids.into_iter().map(|id|(id,obs.own_invulnerability_left(id))).collect(),
        at:obs.tick()});
    brain.super_ops.muster=None;
    log::info!("auto play: stable_u21_curtain_launch tick={} target={target} cell={cell:?}",obs.tick());
}

fn moving_order(out:&Outbox,id:u64)->bool {
    out.orders.iter().any(|o|o.actor==id)
        || out.attachments.iter().any(|a|a.actor==id)
        || out.commands.iter().any(|c|super::factory_handoff::command_actor(c)==Some(id))
}

fn source_members(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,sw:&SuperWeaponType,
    rows:&[SuperAreaActor],source:Cell,offsets:&[Offset],out:&Outbox)->Option<Vec<(u64,Cell)>>
{
    let mut members=Vec::new();
    for row in rows.iter().filter(|r|r.ground) {
        let ty=obs.object_type(rules,row.type_id)?;
        if ty.category==ObjectCategory::Building {
            if !rules.ares_form(){continue;}
            if obs.super_affected(rules,sw,row.id)
                && affected_foundation(rules,obs,row).into_iter().any(|at|includes(source,at,offsets))
            {return None;}
            continue;
        }
        if !includes(source,row.cell,offsets)||!obs.super_affected(rules,sw,row.id){continue;}
        // Even a friendly civilian/engineer in the selected area is not
        // ours to sacrifice. Refuse mixed or changing source cohorts.
        if !row.own{return None;}
        let u=brain.census.units.iter().find(|u|u.entity_id==row.id)?;
        if !stable_vehicle(brain,rules,obs,sw,u)||moving_order(out,row.id)
            || obs.destination(row.id).is_some() {return None;}
        members.push((row.id,row.cell));
    }
    members.sort_unstable();
    (members.len()>=2).then_some(members)
}

fn landing_offset(source:Cell,dest:Cell,actor:Cell)->Option<Cell> {
    translated(dest,i32::from(actor.0)-i32::from(source.0),
        i32::from(actor.1)-i32::from(source.1))
}

fn rear_landing(home:Cell,target:Cell,landing:Cell)->bool{
    let dx=i64::from(target.0)-i64::from(home.0);
    let dy=i64::from(target.1)-i64::from(home.1);
    let lx=i64::from(landing.0)-i64::from(target.0);
    let ly=i64::from(landing.1)-i64::from(target.1);
    dx*lx+dy*ly>0
}

fn landing_score(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    occupied_cells:&BTreeSet<Cell>,visible:&[EnemyEntity],plan:&ChronoPlan,
    envelopes:&mut BTreeMap<u64,Vec<super::safety::Envelope>>,
    reaches:&mut BTreeMap<(u64,u64),i32>)->Option<i64>
{
    let target=visible.iter().find(|e|e.entity_id==plan.target)?;
    if orders::active_capture_prize(brain,rules,obs,*target)
        || obs.visible_enemy_invulnerable(target.entity_id){return None;}
    let mut points=0i64;
    let mut saved=0i64;
    let mut occupied=BTreeSet::new();
    for &(id,from) in &plan.members {
        let at=landing_offset(plan.source,plan.destination,from)?;
        let ty=obs.entity_type(rules,id)?;
        let u=brain.census.units.iter().find(|u|u.entity_id==id)?;
        if !obs.is_cell_visible(at.0,at.1)||!obs.is_cell_in_playfield(at.0,at.1)
            || !obs.is_ground_walkable(at.0,at.1)||!occupied.insert(at)
            || occupied_cells.contains(&at)
            || !orders::building_approachable(obs,ty.movement_zone,at,target.cell)
            || !obs.can_contribute_attack(rules,id,target.entity_id)
            || (!super::tactics::psychic_immune(rules,obs,id)
                && super::tactics::controller_covering(rules,obs,at).is_some())
            || !super::safety::safe_leg(envelopes.entry(id).or_insert_with(||
                super::safety::envelopes(rules,obs,id,visible,true)),at,at,false)
        {return None;}
        let reach=*reaches.entry((id,target.entity_id)).or_insert_with(||
            super::tactics::effective_reach_against(rules,obs,id,target.entity_id));
        let post=super::safety::approach_post(at,target.cell,reach);
        if !obs.is_cell_visible(post.0,post.1)
            ||!obs.is_ground_walkable(post.0,post.1)
            ||!obs.can_reach(ty.movement_zone,at,post)
            ||!super::safety::safe_leg(&envelopes[&id],at,post,false){return None;}
        let walk=orders::building_approachable(obs,ty.movement_zone,from,target.cell);
        let benefit=if walk{cell_distance(from,target.cell)-cell_distance(at,target.cell)}
            else{cell_distance(from,target.cell).max(32)};
        if benefit<=0{return None;}
        points+=i64::from(u.points.max(1));
        saved+=i64::from(benefit);
    }
    // Prefer a safe landing on the far side of a real observed objective
    // relative to our own base. This is only a tie/benefit bonus after all
    // existing landing, occupancy and firing-position checks, never a
    // claim about unseen defenders or a permission to warp into fog.
    let rear=brain.census.base_cell.is_some_and(|home|
        rear_landing(home,target.cell,plan.destination));
    let score=points.saturating_mul(saved);
    // A small incidental relocation isn't a reason to consume this charge.
    (saved>=plan.members.len() as i64*12).then_some(
        if rear{score.saturating_add(score/5)}else{score})
}

/// Shared landing evaluator for both early assembly and actual launch.
/// The first-feasible mode avoids scoring the full target grid for each of
/// several candidate source formations; launch still ranks all valid plans.
/// `source_ready` is false only while charging: the native source click is
/// not yet allowed, so it is checked again once the charge is ready.
fn select_chrono_landing(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType,rows:&[SuperAreaActor],visible:&[EnemyEntity],
    source:Cell,members:&[(u64,Cell)],source_ready:bool,first_feasible:bool,
)->Option<ChronoPlan>{
    if members.len()<2{return None;}
    if source_ready && !obs.super_target_admits(rules,obs.type_id(&sw.id)?,source){return None;}
    let mut targets:Vec<_>=visible.iter().filter(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|ty|ty.category==ObjectCategory::Building
            && (ty.build_const_eligible()||ty.resource_destination||ty.is_base_defense
                ||ty.power>0||ty.factory_type().is_some()))).copied().collect();
    let powered_owners:BTreeSet<_>=visible.iter().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.powered&&super::siege_counter::dangerous_battery(rules,ty))
        &&obs.visible_enemy_building_operational(rules,e.entity_id))
        .filter_map(|e|obs.visible_enemy_house(e.entity_id)).collect();
    targets.sort_by_cached_key(|e|(!brain.asset_ops.clearance_gun(e.entity_id),
        !obs.object_type(rules,e.type_id).is_some_and(|ty|ty.power>0
            &&obs.visible_enemy_house(e.entity_id).is_some_and(|h|powered_owners.contains(&h))),
        std::cmp::Reverse(obs.object_type(rules,e.type_id).map_or(0,|ty|ty.cost)),e.entity_id));
    let head=targets.len().min(8);
    let tail=targets.len()-head;
    if tail>0{targets[head..].rotate_left((obs.tick()/30) as usize%tail);}
    let occupied_cells:BTreeSet<_>=rows.iter().filter(|r|r.ground)
        .flat_map(|r|affected_foundation(rules,obs,r)).collect();
    let mut envelopes=BTreeMap::new();
    let mut reaches=BTreeMap::new();
    let mut best:Option<(i64,ChronoPlan)>=None;
    for target in targets.iter().take(12) {
        for r in [8,12,16] {
            let mut destinations:Vec<_>=[(r,0),(-r,0),(0,r),(0,-r),(r,r),(r,-r),(-r,r),(-r,-r)]
                .into_iter().filter_map(|(dx,dy)|translated(target.cell,dx,dy)).collect();
            // First-feasible charging checks also consider the far side,
            // not just the arbitrary positive-X candidate order.
            destinations.sort_by_key(|&dest|(!brain.census.base_cell.is_some_and(|home|
                rear_landing(home,target.cell,dest)),dest));
            for destination in destinations{
                let plan=ChronoPlan{source,destination,target:target.entity_id,members:members.to_vec()};
                if let Some(score)=landing_score(brain,rules,obs,&occupied_cells,visible,&plan,&mut envelopes,&mut reaches) {
                    if first_feasible{return Some(plan);}
                    let rank=(score,plan.members.len(),std::cmp::Reverse(source),std::cmp::Reverse(destination));
                    if best.as_ref().is_none_or(|(old,p)|rank>(*old,p.members.len(),
                        std::cmp::Reverse(p.source),std::cmp::Reverse(p.destination))) {
                        best=Some((score,plan));
                    }
                }
            }
        }
    }
    best.map(|(_,plan)|plan)
}

/// Inspect the same geometry twice: a provisional useful landing before
/// reserving the source cohort, then native source occupancy/admission at
/// actual launch. Never turn "muster complete" into a launch guarantee.
pub(super) fn chrono_plan(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType,out:&Outbox)->Option<ChronoPlan>
{
    if !obs.forces_enabled(){return None;}
    // Only ground mechanical cargo-free cohorts are eligible. Custom
    // building/cargo/organic effects never become positive warp value.
    let m=brain.super_ops.muster.as_ref().filter(|m|obs.type_id(&sw.id)==Some(m.source_type))?;
    if !m.slots.iter().all(|(&id,&post)|brain.census.unit(id).is_some_and(|u|u.cell==post)
        &&obs.destination(id).is_none()&&obs.attack_target(id).is_none()){
        if obs.tick()%450==0 {
            log::info!("auto play: u28_chrono_wait tick={} reason=source-still-moving members={}",
                obs.tick(),m.slots.len());
        }
        return None;
    }
    let offsets=footprint(rules,sw)?;
    let rows=obs.super_area_actors(rules);
    let visible:Vec<_>=obs.visible_enemy_entities().filter(|e|
        obs.naval_contact_visible(e.entity_id)).collect();
    let Some(members)=source_members(brain,rules,obs,sw,&rows,m.center,&offsets,out)else{
        if obs.tick()%450==0 {
            log::info!("auto play: u28_chrono_wait tick={} reason=source-cohort-not-native-ready",
                obs.tick());
        }
        return None;
    };
    if members.len()!=m.slots.len()||members.iter().any(|(id,p)|m.slots.get(id)!=Some(p)){
        if obs.tick()%450==0 {
            log::info!("auto play: u28_chrono_wait tick={} reason=source-cohort-drift",
                obs.tick());
        }
        return None;
    }
    let plan=select_chrono_landing(brain,rules,obs,sw,&rows,&visible,m.center,&members,true,false);
    if plan.is_none()&&obs.tick()%450==0 {
        log::info!("auto play: u28_chrono_wait tick={} reason=no-legal-landing-at-launch",
            obs.tick());
    }
    plan
}

pub(super) fn recheck_chrono(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sw:&SuperWeaponType,plan:&ChronoPlan,out:&Outbox)->bool
{
    let Some(offsets)=footprint(rules,sw) else{return false;};
    let rows=obs.super_area_actors(rules);
    let visible:Vec<_>=obs.visible_enemy_entities().filter(|e|obs.naval_contact_visible(e.entity_id)).collect();
    let occupied:BTreeSet<_>=rows.iter().filter(|r|r.ground)
        .flat_map(|r|affected_foundation(rules,obs,r)).collect();
    source_members(brain,rules,obs,sw,&rows,plan.source,&offsets,out)
        .is_some_and(|members|members==plan.members)
        && landing_score(brain,rules,obs,&occupied,&visible,plan,&mut BTreeMap::new(),&mut BTreeMap::new()).is_some()
}

#[derive(Debug,Clone,Copy)]
struct Previous {
    cell:Cell,
    warping:bool,
}
#[derive(Debug,Clone,Copy)]
struct Arrival {
    target:Option<u64>,
    since:u64,
    from:Cell,
    warp:bool,
}
#[derive(Debug,Clone,Copy)]
struct PendingLaunch {
    at:u64,
    cell:Cell,
    before:Charge,
}

#[derive(Debug,Default)]
pub(super) struct Director {
    previous:BTreeMap<u64,Previous>,
    pending:BTreeMap<u64,Arrival>,
    expected:BTreeMap<u64,ExpectedWarp>,
    curtain:Option<CurtainReceipt>,
    muster:Option<Muster>,
    muster_retry:u64,
    muster_cursor:usize,
    strikes:BTreeMap<u64,StrikeGroup>,
    withdrawals:BTreeMap<u64,Withdrawal>,
    protected_orders:BTreeMap<u64,(u64,u64)>, // target, short observation validity
    review_after_refusal:bool,
    initialized:bool,
    observed_at:Option<u64>,
    launches:BTreeMap<InternedId,PendingLaunch>,
    ready_previous:Option<BTreeSet<InternedId>>,
}

pub(super) fn observe_ready(brain:&mut AssistBrain,ready:&[InternedId]) {
    let current:BTreeSet<_>=ready.iter().copied().collect();
    if let Some(previous)=brain.super_ops.ready_previous.as_ref(){
        for id in current.difference(previous) {
            // A genuine not-ready -> ready transition (including a new
            // one-time grant) is independent of an earlier refusal.
            brain.super_at.remove(id);
            brain.super_ops.launches.remove(id);
        }
    }
    brain.super_ops.ready_previous=Some(current);
}

pub(super) fn proposed(brain:&mut AssistBrain,obs:&Observation<'_>,id:InternedId,cell:Cell) {
    if let Some(before)=obs.super_charge_state(id){
        brain.super_ops.launches.insert(id,PendingLaunch{at:obs.tick(),cell,before});
    }
}

pub(super) fn refused(brain:&mut AssistBrain,id:InternedId) {
    brain.super_ops.launches.remove(&id);
    if brain.super_ops.curtain.as_ref().is_some_and(|p|p.source_type==id){
        brain.super_ops.curtain=None;
    }
}

pub(super) fn forget_actor(brain:&mut AssistBrain,id:u64){
    brain.super_ops.expected.remove(&id);
    brain.super_ops.pending.remove(&id);
    brain.super_ops.withdrawals.remove(&id);
    brain.super_ops.protected_orders.remove(&id);
    if let Some(m)=brain.super_ops.muster.as_mut(){m.slots.remove(&id);}
    if let Some(p)=brain.super_ops.curtain.as_mut(){p.before.remove(&id);}
    for s in brain.super_ops.strikes.values_mut(){
        s.members.remove(&id);s.protected.remove(&id);s.best.remove(&id);s.origins.remove(&id);
        s.watch.remove(&id);
    }
}

fn retire_muster_orders(brain:&mut AssistBrain,muster:&Muster){
    for (&id,&cell) in &muster.slots {
        brain.tracked.retire_primary(id,crate::sim::control::Goal::Move{cell});
    }
    ordinary::observation_changed(brain);
}

pub(super) fn release_muster(brain:&mut AssistBrain){
    if let Some(muster)=brain.super_ops.muster.take(){
        retire_muster_orders(brain,&muster);
    }
    brain.super_ops.muster_retry=brain.last_tick.saturating_add(180);
}

pub(super) fn emergency_yield(brain:&mut AssistBrain,obs:&Observation<'_>,id:u64){
    if obs.own_warp_in_progress(id){return;}
    if brain.super_ops.expected.remove(&id).is_some(){brain.super_ops.pending.remove(&id);}
    if let Some(m)=brain.super_ops.muster.as_mut(){m.slots.remove(&id);}
    if brain.chrono_trip.as_ref().is_some_and(|t|t.waiting_actor(id)
        &&t.destination_sent_at.is_none()){
        brain.chrono_trip=None;
        release_muster(brain);
    }
}

pub(super) fn cancel_expected_warp(brain:&mut AssistBrain) {
    brain.super_ops.expected.clear();
}

pub(super) fn expect_warp(brain:&mut AssistBrain,now:u64,plan:&ChronoPlan,obs:&Observation<'_>) {
    let objective=obs.observed_object_cell(plan.target).unwrap_or(plan.destination);
    for &(actor,from) in &plan.members{
        let Some(landing)=landing_offset(plan.source,plan.destination,from)else{continue;};
        brain.super_ops.expected.insert(actor,ExpectedWarp{target:plan.target,objective,
            from,landing,until:now.saturating_add(120)});
    }
}

/// Observe state transitions before strategic planners. A launch request or
/// charge change is not an effect receipt; actual new ownership and
/// actual warp completion are the only handoff triggers.
pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    let mut state=std::mem::take(&mut brain.super_ops);
    state.launches.retain(|id,launch|{
        let current=obs.super_charge_state(*id);
        if current!=Some(launch.before) {
            log::info!("auto play: stable_u10_super_state tick={now} type={id:?} cell={:?} before={:?} after={current:?}",
                launch.cell,launch.before);
            return false;
        }
        if now.saturating_sub(launch.at)>=45 {
            brain.super_at.insert(*id,now.saturating_add(30));
            log::debug!("auto play: stable_u10_super_unconfirmed tick={now} type={id:?}");
            return false;
        }
        true
    });
    if state.observed_at.is_some_and(|at|now.saturating_sub(at)<5){
        brain.super_ops=state;return;
    }
    state.observed_at=Some(now);
    let mut current=BTreeMap::new();
    for u in &brain.census.units {
        let id=u.entity_id;
        if u.slot==Slot::Building||u.traits.spawned||!obs.owns_object(id){continue;}
        let warping=obs.own_warp_in_progress(id);
        if u.hand {state.pending.remove(&id);state.expected.remove(&id);continue;}
        current.insert(id,Previous{cell:u.cell,warping});
        let old=state.previous.get(&id).copied();
        let displaced=state.expected.get(&id).is_some_and(|e|
            now<e.until&&old.is_some_and(|p|warp_jump(e.from,e.landing,p.cell,u.cell)));
        if state.initialized && (old.is_none()||warping&&!old.is_some_and(|p|p.warping)||displaced) {
            let from=state.expected.get(&id).map_or_else(||old.map_or(u.cell,|p|p.cell),|e|e.from);
            let target=state.expected.get(&id).map(|e|e.target);
            let event=Arrival{target,since:now,from,warp:warping||displaced};
            if event.warp{
                state.pending.insert(id,event);
                if let Some(e)=state.expected.get_mut(&id){e.until=now.saturating_add(900);}
            }else{state.pending.entry(id).or_insert(event);}
        }
    }
    // Loss of ownership invalidates prior own claims immediately, including
    // stale memory when an enemy controller later releases the same ID.
    // Clear the super-operation's own records as well as the other owners.
    // Otherwise a released mind-controlled ID can rejoin its obsolete
    // strike when it returns before the next dispatch sample.
    let lost:Vec<_>=state.previous.keys().filter(|id|
        !obs.owns_object(**id)||obs.owned_by_hand(**id)).copied().collect();
    for id in lost {
        state.pending.remove(&id);
        state.expected.remove(&id);
        state.withdrawals.remove(&id);
        state.protected_orders.remove(&id);
        if let Some(m)=state.muster.as_mut(){m.slots.remove(&id);}
        if let Some(r)=state.curtain.as_mut(){r.before.remove(&id);}
        for group in state.strikes.values_mut(){
            group.members.remove(&id);group.protected.remove(&id);
            group.best.remove(&id);group.origins.remove(&id);group.watch.remove(&id);
        }
        brain.tracked.reset_actor(id);
        brain.safety.forget(id);
        brain.squads.release_actor(id);
        brain.maritime.tasks.remove(&id);
        ordinary::forget_actor(brain,id);
    }
    state.strikes.retain(|_,g|!g.members.is_empty());
    state.previous=current;
    state.initialized=true;
    state.expected.retain(|id,e|(now<e.until||obs.own_warp_in_progress(*id))
        &&obs.owns_object(*id)&&!obs.owned_by_hand(*id));
    if let Some(mut receipt)=state.curtain.take(){
        let mut received=Vec::new();
        receipt.before.retain(|id,prior|{
            if !obs.owns_object(*id)||obs.owned_by_hand(*id){return false;}
            if obs.own_invulnerability_left(*id)>*prior{
                received.push(*id);false
            }else{true}
        });
        if !received.is_empty(){
            let group=state.strikes.entry(receipt.target).or_insert_with(||StrikeGroup{
                target:receipt.target,cell:receipt.cell,members:BTreeSet::new(),best:BTreeMap::new(),
                hp:None,progress:now,protected:BTreeSet::new(),origins:BTreeMap::new(),
                watch:BTreeMap::new()});
            for id in received{
                brain.tracked.reset_actor(id);
                brain.squads.release_actor(id);
                ordinary::forget_actor(brain,id);
                group.members.insert(id);group.protected.insert(id);
                if let Some(u)=brain.census.unit(id){group.origins.insert(id,u.cell);}
                log::info!("auto play: stable_u21_curtain_receipt tick={now} actor={id} target={} shield={}",
                    receipt.target,obs.own_invulnerability_left(id));
            }
        }
        if !receipt.before.is_empty()&&now.saturating_sub(receipt.at)<90{state.curtain=Some(receipt);}
    }
    let candidates:Vec<_>=state.pending.iter().map(|(&id,a)|(id,*a)).collect();
    let mut delivered=0usize;
    let mut relocated=0usize;
    // Build the visible target list only if some arrival is actually ready.
    let mut visible=None::<Vec<EnemyEntity>>;
    for (id,arrival) in candidates {
        if !obs.owns_object(id)||obs.owned_by_hand(id)||obs.health(id).is_none_or(|hp|hp<=0) {
            state.pending.remove(&id);continue;
        }
        let expired_warp=arrival.warp&&now.saturating_sub(arrival.since)>=STRIKE_NO_PROGRESS
            &&!obs.own_warp_in_progress(id);
        let Some(u)=brain.census.unit(id).copied() else{
            if expired_warp{state.pending.remove(&id);state.expected.remove(&id);}
            continue;
        };
        if !obs.forces_enabled(){state.pending.remove(&id);continue;}
        if !u.controllable()||u.in_service()||obs.own_warp_in_progress(id)
            || brain.census.factory_handoffs.contains_key(&id)
            || obs.inside_transport(id).is_some()
            || brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
            || brain.tracked.tasks.get(id).is_some() {
            if expired_warp {
                state.pending.remove(&id);state.expected.remove(&id);
                log::info!("auto play: ap004_warp_handoff_expired tick={now} actor={id} reason=other-owner-or-unavailable");
            }
            continue;
        }
        if state.expected.contains_key(&id)&&!arrival.warp{continue;}
        state.pending.remove(&id);
        let expected=state.expected.remove(&id);
        // Production, mind-control and script reinforcements share this
        // route. Existing specialists keep their native job.
        if !u.traits.combat||u.traits.harvester||u.traits.yard_maker||u.traits.irreplaceable
            || u.traits.suicide||u.traits.captures{continue;}
        brain.tracked.reset_actor(id);
        brain.safety.forget(id);
        brain.squads.release_actor(id);
        brain.maritime.tasks.remove(&id);
        ordinary::forget_actor(brain,id);
        delivered+=1;
        if arrival.warp&&cell_distance(arrival.from,u.cell)>2{
            relocated+=1;
            if let Some(e)=expected.filter(|e|cell_distance(e.landing,u.cell)<=6){
                let target=e.target;
                let cell=obs.observed_object_cell(target).unwrap_or(e.objective);
                let group=state.strikes.entry(target).or_insert_with(||StrikeGroup{
                    target,cell,members:BTreeSet::new(),best:BTreeMap::new(),
                    hp:obs.visible_enemy_contains(target).then(||obs.health(target)).flatten(),
                    progress:now,protected:BTreeSet::new(),origins:BTreeMap::new(),
                    watch:BTreeMap::new()});
                group.members.insert(id);group.progress=now;
                group.watch.entry(id).or_insert_with(||StrikeProgress::new(
                    now,u.cell,obs.own_rearm_start(id),obs.own_ammo(id)));
                log::info!("auto play: stable_u20_strike_arrival tick={now} actor={id} target={target} cell={:?}",u.cell);
                continue;
            }
        }
        let enemies=visible.get_or_insert_with(||obs.visible_enemy_entities()
            .filter(|e|obs.naval_contact_visible(e.entity_id)).collect());
        let target=enemies.iter().filter(|e|
            cell_distance(u.cell,e.cell)<=24
            && obs.can_contribute_attack(rules,id,e.entity_id)
            && obs.can_engage(rules,id,e.entity_id)
            && !orders::active_capture_prize(brain,rules,obs,**e)
            && (obs.engage(rules,id,e.entity_id)==crate::sim::control::observation::Engage::Ready
                || obs.entity_type(rules,id).is_some_and(|ty|
                    orders::building_approachable(obs,ty.movement_zone,u.cell,e.cell))))
            .min_by_key(|e|(arrival.target!=Some(e.entity_id),
                cell_distance(u.cell,e.cell),e.entity_id));
        if let Some(e)=target {
            ordinary::resume_delivery(brain,id,e.entity_id,now);
        }
        log::debug!("auto play: stable_u10_actor_ready tick={now} actor={id} warp={} waited={} target={:?}",
            arrival.warp,now.saturating_sub(arrival.since),target.map(|e|e.entity_id));
    }
    if delivered>0{
        // The local delivery preference already invalidates its front.
        // Regroup at the next normal review; no whole-army rebuild per
        // factory product. Warp arrivals can be included by ordinary now.
        log::debug!("auto play: stable_u10_arrivals tick={now} ready={delivered} relocated={relocated}");
    }
    brain.super_ops=state;
}

pub(super) fn protected_commitment(brain:&AssistBrain,obs:&Observation<'_>,
    id:u64,target:u64)->bool{
    brain.super_ops.protected_orders.get(&id).is_some_and(|(t,until)|
        *t==target&&obs.tick()<*until&&obs.own_invulnerability_left(id)>90
        &&obs.visible_enemy_contains(target))
}

fn shield_member_budget(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    target:u64,cell:Cell,origin:Option<Cell>)->Option<(u64,u64,u64)>{
    let id=u.entity_id;
    if obs.out_of_ammo(id)||!obs.can_contribute_attack(rules,id,target)
        ||!orders::admits(rules,obs,id,&crate::sim::control::Goal::Attack{target}){
        return None;
    }
    let fire=obs.fire_estimate(rules,id,target);
    if fire.uncertain||fire.output90_milli==0{return None;}
    let approach=travel_estimate(rules,obs,id,u.cell,cell,target);
    let reach=super::tactics::effective_reach_against(rules,obs,id,target);
    let post=super::safety::approach_post(u.cell,cell,reach);
    let speed=obs.entity_type(rules,id).map_or(1,|ty|ty.speed.max(1)) as u64;
    let exit=origin.map_or(approach,|origin|
        (cell_distance(post,origin).max(0) as u64).saturating_mul(150).div_ceil(speed));
    Some((fire.output90_milli,obs.own_invulnerability_left(id),
        approach.saturating_add(exit).saturating_add(90)))
}

fn begin_withdrawal(brain:&mut AssistBrain,id:u64,now:u64){
    brain.super_ops.protected_orders.remove(&id);
    brain.tracked.cancel_for_safety(id);
    brain.super_ops.withdrawals.entry(id).or_insert(Withdrawal{
        post:None,best:i32::MAX,progress:now});
    log::debug!("auto play: stable_u22_strike_withdraw tick={now} actor={id}");
}

fn dispatch_withdrawals(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,visible:&[EnemyEntity]){
    use crate::sim::control::Goal;
    use super::tracked::TrackedKind;
    let now=obs.tick();
    for (id,mut w) in std::mem::take(&mut brain.super_ops.withdrawals){
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        if !u.controllable()||u.in_service()||brain.safety.reserved(rules,obs,&u)
            ||brain.tracked.tasks.get(id).is_some(){continue;}
        let here_safe=super::safety::safe_attack_leg(rules,obs,&u,u.cell,visible);
        if here_safe&&obs.attack_target(id).is_none()
            &&obs.destination(id).is_none(){
            brain.tracked.reset_actor(id);
            log::debug!("auto play: stable_u22_strike_withdrawn tick={now} actor={id}");
            continue;
        }
        if let Some(p)=w.post{
            let d=cell_distance(u.cell,p);
            if d<w.best{w.best=d;w.progress=now;}
        }
        if now.saturating_sub(w.progress)>=450{
            // Hand a stalled withdrawal to the existing recovery owner.
            // Do not send it back to its old offensive target.
            brain.safety.abandon(id);
            brain.tracked.cancel_for_safety(id);
            continue;
        }
        if !out.ordered_this_frame(id)&&!brain.tracked.held(now,id){
            let goal=if here_safe{
                if obs.attack_target(id).is_some()||obs.destination(id).is_some(){
                    Some(Goal::Stop)
                }else{None}
            }else{
                let post=w.post.or_else(||obs.destination(id)).filter(|p|
                    obs.destination(id)==Some(*p)
                    &&super::safety::withdrawal_leg_safe(rules,obs,&u,*p,visible))
                    .or_else(||super::safety::local_reset_post(rules,obs,&u,visible,
                        brain.census.rally.unwrap_or(u.cell)));
                if let Some(p)=post{
                    if w.post!=Some(p){w.post=Some(p);w.best=cell_distance(u.cell,p);}
                    (obs.destination(id)!=Some(p)).then_some(Goal::Move{cell:p})
                }else{None}
            };
            if let Some(g)=goal{
                let cell=match g{Goal::Move{cell}=>Some(cell),_=>None};
                if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Move,None,cell,g){
                    out.allow_disengagement(id,g);
                }
            }
        }
        brain.super_ops.withdrawals.insert(id,w);
    }
}

pub(super) fn attack_not_admitted(brain:&mut AssistBrain,id:u64,goal:crate::sim::control::Goal){
    if matches!(goal,crate::sim::control::Goal::Attack{target}
        if brain.super_ops.protected_orders.get(&id).is_some_and(|(t,_)|*t==target)){
        brain.super_ops.review_after_refusal=true;
    }
}

fn release_strike_actor(brain:&mut AssistBrain,id:u64,target:u64){
    brain.tracked.retire_primary(id,crate::sim::control::Goal::Attack{target});
    ordinary::observation_changed(brain);
}

pub(super) fn dispatch_strikes(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    use crate::sim::control::{Goal,observation::Engage};
    use super::tracked::TrackedKind;
    let now=obs.tick();
    if now%15!=0&&!brain.super_ops.review_after_refusal{return;}
    brain.super_ops.review_after_refusal=false;
    brain.super_ops.protected_orders.clear();
    if brain.super_ops.strikes.is_empty()&&brain.super_ops.withdrawals.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let groups=std::mem::take(&mut brain.super_ops.strikes);
    for (_,mut group) in groups{
        group.members.retain(|id|brain.census.unit(*id).is_some_and(|u|
            u.controllable()&&!u.in_service()&&!brain.safety.reserved(rules,obs,u))
            &&brain.tracked.tasks.get(*id).is_none());
        group.protected.retain(|id|group.members.contains(id));
        group.origins.retain(|id,_|group.members.contains(id));
        group.watch.retain(|id,_|group.members.contains(id)&&!group.protected.contains(id));
        if group.members.is_empty(){continue;}
        let mut members:Vec<_>=group.members.iter().filter_map(|id|brain.census.unit(*id).copied()).collect();
        let compatible=|e:&&EnemyEntity|!obs.visible_enemy_invulnerable(e.entity_id)
            &&!orders::active_capture_prize(brain,rules,obs,**e)
            &&members.iter().any(|u|obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
                &&obs.entity_type(rules,u.entity_id).is_some_and(|ty|
                    orders::building_approachable(obs,ty.movement_zone,u.cell,e.cell)));
        let target=visible.iter().find(|e|e.entity_id==group.target)
            .filter(compatible)
            .or_else(||visible.iter().filter(|e|cell_distance(e.cell,group.cell)<=24)
                .filter(compatible).min_by_key(|e|(cell_distance(e.cell,group.cell),e.entity_id)));
        // This review is independent of Outbox budget, target selection,
        // team-level damage, and L2 requests. One working gun cannot renew
        // every other participant's reservation forever.
        let objective=target.map_or(group.cell,|e|e.cell);
        let selected=target.map(|e|e.entity_id);
        let mut expired=Vec::new();
        for u in &members {
            let id=u.entity_id;
            if group.protected.contains(&id){continue;}
            let rearm=obs.own_rearm_start(id);
            let ammo=obs.own_ammo(id);
            let native=u.mission.known()==Some(crate::sim::mission::MissionType::Attack)
                &&selected.is_some()&&obs.attack_target(id)==selected;
            let clock=group.watch.entry(id).or_insert_with(||
                StrikeProgress::new(now,u.cell,rearm,ammo));
            if clock.sample(now,u.cell,objective,rearm,ammo,native){expired.push(id);}
            else if clock.progress==now{group.progress=now;}
        }
        for id in expired{
            group.members.remove(&id);group.best.remove(&id);
            group.origins.remove(&id);group.watch.remove(&id);
            release_strike_actor(brain,id,group.target);
            log::info!("auto play: ap004_strike_release tick={now} actor={id} target={} reason=individual-no-progress",group.target);
        }
        if group.members.is_empty(){continue;}
        members.retain(|u|group.members.contains(&u.entity_id));
        let Some(target)=target else{
            // A missing object in fog is not proof of destruction. Keep
            // the detached cohort local, never send it to its original home
            // while its landing region still needs observation.
            if group.protected.is_empty()&&!obs.is_cell_visible(group.cell.0,group.cell.1)
                &&now.saturating_sub(group.progress)<900{
                brain.super_ops.strikes.insert(group.target,group);
            }else{
                for id in &group.members{
                    if group.protected.contains(id){begin_withdrawal(brain,*id,now);}
                    else{release_strike_actor(brain,*id,group.target);}
                }
                log::info!("auto play: stable_u20_strike_end tick={now} target={} reason=local_complete_or_unobserved",group.target);
            }
            continue;
        };
        if group.target!=target.entity_id{
            group.target=target.entity_id;group.cell=target.cell;
            // Re-ranking a target is not evidence of either movement or fire.
            group.best.clear();group.hp=None;
        }
        group.cell=target.cell;
        let hp=obs.visible_enemy_contains(group.target).then(||obs.health(group.target)).flatten();
        if hp.zip(group.hp).is_some_and(|(a,b)|a<b){group.progress=now;}
        group.hp=hp;
        for u in &members{
            let d=cell_distance(u.cell,group.cell);
            let best=group.best.entry(u.entity_id).or_insert(d);
            if d<*best{*best=d;group.progress=now;}
        }
        if now.saturating_sub(group.progress)>=900{
            for id in &group.members{
                if group.protected.contains(id){begin_withdrawal(brain,*id,now);}
                else{release_strike_actor(brain,*id,group.target);}
            }
            log::info!("auto play: stable_u20_strike_end tick={now} target={} reason=stalled",group.target);
            continue;
        }
        let goal=Goal::Attack{target:group.target};
        let mut budgets=BTreeMap::new();
        for u in &members{
            let id=u.entity_id;
            if !group.protected.contains(&id)||out.ordered_this_frame(id)
                ||brain.tracked.held(now,id)||obs.out_of_ammo(id)
                ||!obs.can_contribute_attack(rules,id,group.target)
                ||!orders::admits(rules,obs,id,&goal){continue;}
            if let Some(budget)=shield_member_budget(rules,obs,u,group.target,group.cell,
                group.origins.get(&id).copied()){budgets.insert(id,budget);}
        }
        let protected=sustainable_shield_group(hp.unwrap_or(0),budgets);
        let mut withdrawing=Vec::new();
        for u in &members{
            let id=u.entity_id;
            if out.ordered_this_frame(id){continue;}
            if brain.tracked.held(now,id)||obs.out_of_ammo(id)
                ||!obs.can_contribute_attack(rules,id,group.target)
                ||!orders::admits(rules,obs,id,&Goal::Attack{target:group.target}){
                if group.protected.contains(&id){withdrawing.push(id);}
                continue;
            }
            let ready=obs.engage(rules,id,group.target)==Engage::Ready;
            let reach=super::tactics::effective_reach_against(rules,obs,id,group.target);
            let post=super::safety::approach_post(u.cell,group.cell,reach);
            let covered=protected.contains(&id);
            let normal_safe=ready&&super::safety::firing_here(rules,obs,u,group.target)
                ||super::safety::safe_attack_leg(rules,obs,u,post,&visible);
            if !covered&&!normal_safe&&group.protected.contains(&id){
                withdrawing.push(id);
                continue;
            }
            if !covered&&!normal_safe{continue;}
            if covered{brain.super_ops.protected_orders.insert(id,(group.target,now.saturating_add(15)));}
            if obs.attack_target(id)==Some(group.target){continue;}
            let _=orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Attack,Some(group.target),Some(group.cell),Goal::Attack{target:group.target});
        }
        for id in withdrawing{
            group.members.remove(&id);group.protected.remove(&id);
            group.origins.remove(&id);group.best.remove(&id);
            begin_withdrawal(brain,id,now);
        }
        if group.members.is_empty(){continue;}
        // Two arrival batches targeting the same local objective merge.
        if let Some(old)=brain.super_ops.strikes.get_mut(&group.target){
            old.members.extend(group.members);old.protected.extend(group.protected);
            old.origins.extend(group.origins);
            old.watch.extend(group.watch);
            old.progress=old.progress.max(group.progress);
        }else{brain.super_ops.strikes.insert(group.target,group);}
    }
    dispatch_withdrawals(brain,rules,obs,out,&visible);
}

pub(super) fn reconcile_protected_output(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox)->bool{
    use crate::sim::control::Goal;
    use crate::sim::mission::MissionType;
    if brain.super_ops.protected_orders.is_empty(){return false;}
    let now=obs.tick();
    let proposed:BTreeMap<_,_>=out.orders.iter().filter(|o|
        brain.super_ops.protected_orders.contains_key(&o.actor))
        .map(|o|(o.actor,o.goal)).collect();
    let mut removed=BTreeMap::<u64,BTreeSet<u64>>::new();
    for (&target,group) in &brain.super_ops.strikes{
        let approved:BTreeSet<_>=group.protected.iter().copied().filter(|id|
            brain.super_ops.protected_orders.get(id).is_some_and(|(t,until)|
                *t==target&&now<*until)).collect();
        if approved.is_empty(){continue;}
        let surviving:BTreeSet<_>=approved.iter().copied().filter(|id|
            obs.own_invulnerability_left(*id)>90&&brain.census.unit(*id).is_some_and(|u|
                u.controllable()&&!u.in_service()&&!obs.out_of_ammo(*id)
                &&!brain.safety.reserved(rules,obs,u))
            &&proposed.get(id).map_or_else(||obs.attack_target(*id)==Some(target)
                &&brain.census.unit(*id).is_some_and(|u|u.mission.known()==Some(MissionType::Attack)),
                |g|*g==(Goal::Attack{target}))).collect();
        let visible=obs.visible_enemy_contains(target)&&!obs.visible_enemy_invulnerable(target);
        if visible&&surviving==approved{continue;}
        let mut budgets=BTreeMap::new();
        if visible{
            let at=obs.observed_object_cell(target).unwrap_or(group.cell);
            for id in surviving{
                if let Some(u)=brain.census.unit(id){
                    if let Some(b)=shield_member_budget(rules,obs,u,target,at,group.origins.get(&id).copied()){
                        budgets.insert(id,b);
                    }
                }
            }
        }
        let kept=sustainable_shield_group(if visible{obs.health(target).unwrap_or(0)}else{0},budgets);
        let rejected:BTreeSet<_>=approved.difference(&kept).copied().collect();
        if !rejected.is_empty(){removed.insert(target,rejected);}
    }
    if removed.is_empty(){return false;}
    for (target,ids) in removed{
        if let Some(group)=brain.super_ops.strikes.get_mut(&target){
            for id in &ids{
                group.members.remove(id);group.protected.remove(id);
                group.origins.remove(id);group.best.remove(id);
            }
        }
        for &id in &ids{begin_withdrawal(brain,id,now);}
        super::safety::stop_rejected_attack(brain,rules,obs,out,target,&ids);
        log::debug!("auto play: stable_u23_shield_output_changed tick={now} target={target} detached={}",ids.len());
    }
    brain.super_ops.strikes.retain(|_,g|!g.members.is_empty());
    true
}

pub(super) fn transitioning(brain:&AssistBrain,obs:&Observation<'_>,id:u64)->bool {
    obs.own_warp_in_progress(id)
        || brain.chrono_trip.as_ref().is_some_and(|trip|trip.waiting_actor(id))
}

/// No direct orders or attachments to a unit in native teleport transit.
/// For source selection, later emergency orders win: the final warp planner
/// revalidates and does not send the second click over them.
pub(super) fn filter_native_transit(brain:&mut AssistBrain,obs:&Observation<'_>,out:&mut Outbox) {
    let urgent:Vec<_>=out.orders.iter().filter(|order|
        !obs.own_warp_in_progress(order.actor)
        &&brain.super_ops.expected.contains_key(&order.actor)
        &&brain.safety.urgent_order(order.actor,order.goal,obs.tick()))
        .map(|o|o.actor).collect();
    for id in urgent{
        brain.super_ops.expected.remove(&id);
        brain.super_ops.pending.remove(&id);
    }
    let mut removed=BTreeSet::new();
    let transit=|id|obs.own_warp_in_progress(id)
        ||brain.super_ops.expected.contains_key(&id);
    out.review_retain_orders(|order|{
        if transit(order.actor){removed.insert(order.actor);false}else{true}
    });
    out.attachments.retain(|a|{
        if transit(a.actor){removed.insert(a.actor);false}else{true}
    });
    out.commands.retain(|c|{
        if let Some(id)=super::factory_handoff::command_actor(c).filter(|id|transit(*id)){
            removed.insert(id);false
        }else{true}
    });
    for id in removed{brain.tracked.cancel_for_safety(id);}
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn ap005_rear_landing_uses_relative_geometry_not_map_identity(){
        assert!(rear_landing((5,20),(20,20),(28,20)));
        assert!(!rear_landing((5,20),(20,20),(12,20)));
        assert!(!rear_landing((5,20),(20,20),(20,28)));
        assert!(!rear_landing((20,20),(20,20),(28,20)));
    }

    #[test]
    fn ap004_strike_target_churn_is_not_progress(){
        let mut w=StrikeProgress::new(0,(20,20),Some(10),Some(5));
        for now in (15..900).step_by(15) {
            let target=if now%30==0{(10,20)}else{(30,20)};
            assert!(!w.sample(now,(20,20),target,Some(10),Some(5),false));
        }
        assert!(w.sample(900,(20,20),(30,20),Some(10),Some(5),false));
    }

    #[test]
    fn ap004_strike_real_advance_and_weapon_cycle_renew_only_that_actor(){
        let mut active=StrikeProgress::new(0,(20,20),Some(10),Some(5));
        let mut idle=active;
        assert!(!active.sample(600,(23,20),(30,20),Some(10),Some(5),false));
        assert!(!active.sample(900,(23,20),(30,20),Some(11),Some(5),true));
        assert!(idle.sample(900,(20,20),(30,20),Some(10),Some(5),false));
        assert!(!active.sample(1799,(23,20),(30,20),Some(11),Some(5),true));
        assert!(active.sample(1800,(23,20),(30,20),Some(11),Some(5),true));
    }

    #[test]
    fn ap004_strike_small_pivots_and_unrelated_weapon_activity_do_not_renew(){
        let mut w=StrikeProgress::new(0,(20,20),Some(10),Some(5));
        assert!(!w.sample(300,(21,20),(30,20),Some(11),Some(4),false));
        assert!(!w.sample(600,(20,20),(10,20),Some(12),Some(3),false));
        assert!(w.sample(900,(21,20),(30,20),Some(13),Some(2),false));
    }

    #[test]
    fn u21_warp_jump_requires_the_planned_landing_region(){
        assert!(warp_jump((10,10),(40,40),(10,10),(41,40)));
        assert!(!warp_jump((10,10),(40,40),(38,40),(40,40)));
        assert!(!warp_jump((10,10),(40,40),(10,10),(80,80)));
        assert!(!warp_jump((10,10),(40,40),(10,10),(11,10)));
    }

    #[test]
    fn u21_curtain_needs_time_to_fight_and_withdraw(){
        assert!(protected_budget(750,200,200));
        assert!(!protected_budget(750,400,0));
        assert!(!protected_budget(750,200,400));
        assert!(!protected_budget(89,0,0));
        assert_eq!(combat_ticks(100,100_000),Some(139));
        assert_eq!(combat_ticks(100,0),None);
    }

    #[test]
    fn u22_shield_group_recomputes_after_member_withdrawal(){
        let budget=BTreeMap::from([(1,(100_000,300,100)),(2,(100_000,100,100))]);
        assert_eq!(sustainable_shield_group(100,budget),BTreeSet::from([1]));
        let budget=BTreeMap::from([(1,(100_000,200,100)),(2,(100_000,100,100))]);
        assert!(sustainable_shield_group(100,budget).is_empty());
    }

    #[test]
    fn empty_center_covers_eight_tanks() {
        let mut scores=BTreeMap::new();
        let offsets=rectangle(3,3);
        for &(dx,dy) in &offsets {
            if (dx,dy)!=(0,0){add_coverage(&mut scores,translated((30,30),dx,dy).unwrap(),&offsets,100);}
        }
        let best=ranked(scores)[0];
        assert_eq!(best.0,(30,30));
        assert_eq!(best.1.count,8);
    }
    #[test]
    fn all_nine_vehicles_win_over_one_expensive_hull() {
        let mut scores=BTreeMap::new();
        let offsets=rectangle(3,3);
        for &(dx,dy) in &offsets {
            add_coverage(&mut scores,translated((30,30),dx,dy).unwrap(),&offsets,800);
        }
        add_coverage(&mut scores,(70,70),&offsets,3000);
        let best=ranked(scores)[0];
        assert_eq!(best.0,(30,30));
        assert_eq!(best.1.count,9);
    }
    #[test]
    fn friendly_collateral_disqualifies_best_center() {
        let mut scores=BTreeMap::new();
        let offsets=rectangle(3,3);
        add_coverage(&mut scores,(30,30),&offsets,1000);
        add_coverage(&mut scores,(70,70),&offsets,500);
        add_risk(&mut scores,(30,30),&offsets,0,true);
        assert!(ranked(scores).iter().all(|(at,_)|includes(*at,(70,70),&offsets)));
    }
    #[test]
    fn dominator_prefers_nine_capturable_vehicles_to_an_immune_prize() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nDominatorCaptureRange=1\nDominatorDamage=0\n\
             [VehicleTypes]\n0=U10TANK\n1=U10IMMUNE\n\
             [SuperWeaponTypes]\n0=U10DOM\n\
             [U10DOM]\nType=PsychicDominator\n\
             [U10TANK]\nStrength=300\nSpeed=5\nCost=900\nArmor=heavy\nPrimary=Gun\n\
             [U10IMMUNE]\nStrength=300\nSpeed=5\nCost=5000\nArmor=heavy\nPrimary=Gun\nImmuneToPsionics=yes\n\
             [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=WH\nProjectile=Shot\n\
             [Shot]\nAG=yes\nAA=no\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).unwrap();
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,42);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        for y in 19..=21 {
            for x in 19..=21 {
                sim.spawn_object("U10TANK","Russians",x,y,255,&rules).unwrap();
            }
        }
        sim.spawn_object("U10IMMUNE","Russians",8,8,255,&rules).unwrap();
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let brain=AssistBrain::new(42);
        let sw=rules.super_weapon("U10DOM").unwrap();
        assert_eq!(dominator_cell(&brain,&rules,&obs,sw),Some((20,20)));
    }

    #[test]
    fn newly_ready_grant_does_not_inherit_an_old_retry() {
        let id=InternedId::from_index(7);
        let mut brain=AssistBrain::new(42);
        observe_ready(&mut brain,&[id]);
        brain.super_at.insert(id,600);
        observe_ready(&mut brain,&[id]);
        assert_eq!(brain.super_at.get(&id).copied(),Some(600));
        observe_ready(&mut brain,&[]);
        observe_ready(&mut brain,&[id]);
        assert!(!brain.super_at.contains_key(&id));
    }

    #[test]
    fn teleport_keeps_every_member_offset_and_rejects_map_wrap() {
        assert_eq!(landing_offset((30,30),(80,80),(29,31)),Some((79,81)));
        assert_eq!(landing_offset((30,30),(0,0),(29,29)),None);
    }
}
