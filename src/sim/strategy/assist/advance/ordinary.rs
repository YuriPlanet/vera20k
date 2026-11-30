//! Stable M1: ordinary ground command, not another tactical bidder.
//!
//! Own conventional mobile combatants from readiness, including defenders.
//! An actor has one ordinary Attack objective at a time. Native combat owns
//! the actual approach, fire, reload and turret. Specialists and finite
//! emergency/retreat operations have explicit handoff; old ordinary advance,
//! local-contact, idle pressure, guard and replay issuers do not own this set.

use std::collections::{BTreeMap, BTreeSet};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::{Goal, brain::Outbox, observation::{EnemyEntity, Engage, Observation}};
use crate::sim::mission::MissionType;
use super::super::{AssistBrain, census::Unit, doctrine, orders, squads, tactics, safety};
use super::super::tracked::TrackedKind;
use super::{cell_distance, fire_support, isolated_battery_approach, targets};

const REVIEW: u64 = 15;
const PLAN: u64 = 60;
const STALL: u64 = 900;
const RETRY: u64 = 900;
const CONTACT: i32 = 14;
const HOME_CONTACT: i32 = 24;

#[derive(Clone, Copy, Debug)]
struct Job {
    target: u64,
    best_hp: i32,
    best_distance: i32,
    progress: u64,
}

impl Job {
    fn new(now:u64,target:u64,hp:i32,distance:i32)->Self {
        Self {target,best_hp:hp,best_distance:distance,progress:now}
    }

    fn sample(&mut self,now:u64,hp:i32,distance:i32) {
        if hp<self.best_hp || distance<self.best_distance {self.progress=now;}
        self.best_hp=self.best_hp.min(hp);
        self.best_distance=self.best_distance.min(distance);
    }

    fn stalled(self,now:u64)->bool {now.saturating_sub(self.progress)>=STALL}
}

/// Actual cohorts are disjoint and retain their assembly point until
/// launch, rather than following a moving "nearest unit" every review.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Front {
    cell:(u16,u16),
    rally:(u16,u16),
    required:i32,
    minimum:usize,
    advancing:bool,
    best_assembled:i32,
    progress:u64,
}

fn sufficient(points:i32,count:usize,required:i32,minimum:usize)->bool {
    points>0 && points>=required && count>=minimum
}

#[derive(Debug,Default)]
pub(in crate::sim::strategy::assist) struct Director {
    roster:BTreeSet<u64>,
    jobs:BTreeMap<u64,Job>,
    retry:BTreeMap<(u64,u64),u64>,
    returning:BTreeMap<u64,((u16,u16),u64)>,
    focus:Option<u64>,
    groups:BTreeMap<u64,Front>,
    fronts:BTreeMap<u64,u64>,
    // actor -> (target, actual post, best distance, last progress)
    gathering:BTreeMap<u64,(u64,(u16,u16),i32,u64)>,
    last_plan:Option<u64>,
    deliveries:BTreeMap<u64,(u64,u64)>,
}

pub(in crate::sim::strategy::assist) fn member(brain:&AssistBrain,actor:u64)->bool {
    brain.ordinary.roster.contains(&actor)
}

/// A single bounded recon loan can take a truly idle line actor, but never
/// one with a live strategic objective. Readiness removes that loan next tick.
pub(in crate::sim::strategy::assist) fn search_ready(brain:&AssistBrain,actor:u64)->bool {
    !brain.ordinary.fronts.contains_key(&actor) && !brain.ordinary.jobs.contains_key(&actor)
        && !brain.ordinary.returning.contains_key(&actor)
}

/// A specialist may borrow a front's member for that front's own barrier,
/// not merely because it happens to be on a global Attack roster.
pub(in crate::sim::strategy::assist) fn committed_elsewhere(
    brain:&AssistBrain,actor:u64,at:(u16,u16),
)->bool {
    brain.ordinary.fronts.get(&actor).and_then(|id|brain.ordinary.groups.get(id))
        .is_some_and(|front|cell_distance(front.cell,at)>squads::PUSH_MEET_CELLS)
}

pub(in crate::sim::strategy::assist) fn assigned_target(brain:&AssistBrain,actor:u64)->Option<u64> {
    brain.ordinary.fronts.get(&actor).copied()
}

pub(in crate::sim::strategy::assist) fn forget_actor(brain:&mut AssistBrain,actor:u64) {
    let had=brain.ordinary.roster.remove(&actor)
        | brain.ordinary.jobs.remove(&actor).is_some()
        | brain.ordinary.fronts.remove(&actor).is_some()
        | brain.ordinary.gathering.remove(&actor).is_some()
        | brain.ordinary.returning.remove(&actor).is_some()
        | brain.ordinary.deliveries.remove(&actor).is_some();
    brain.ordinary.retry.retain(|(id,_),_|*id!=actor);
    if had {brain.ordinary.last_plan=None;}
}

pub(in crate::sim::strategy::assist) fn resume_delivery(brain:&mut AssistBrain,actor:u64,target:u64,now:u64) {
    brain.ordinary.deliveries.insert(actor,(target,now.saturating_add(900)));
    brain.ordinary.last_plan=None;
}

const REOBSERVE_HOLD:u64=900;

pub(in crate::sim::strategy::assist) fn observation_changed(brain:&mut AssistBrain) {
    brain.ordinary.last_plan=None;
}

fn front_in_fog(brain:&AssistBrain,obs:&Observation<'_>,id:u64,front:&Front)->bool {
    brain.recon.hidden_hostile_site(obs,id).is_some_and(|(cell,seen)|
        cell==front.cell && obs.tick().saturating_sub(seen)<=REOBSERVE_HOLD)
}

pub(in crate::sim::strategy::assist) fn needs_observation(
    brain:&AssistBrain,obs:&Observation<'_>,id:u64)->bool {
    brain.ordinary.groups.get(&id).is_some_and(|f|front_in_fog(brain,obs,id,f))
}

pub(in crate::sim::strategy::assist) fn reobserve_target(
    brain:&AssistBrain,obs:&Observation<'_>,actor:u64)->Option<u64> {
    if brain.ordinary.returning.contains_key(&actor) {return None;}
    brain.ordinary.fronts.get(&actor).copied()
        .filter(|id|needs_observation(brain,obs,*id))
}

/// Existing regional operation requirements for procurement. Assigned
/// strength is credited once per actor and only when actually available.
pub(in crate::sim::strategy::assist) fn reinforcement_needs(
    brain:&AssistBrain,obs:&Observation<'_>,
)->Vec<(u64,(u16,u16),i32,i32)>{
    let mut strength=BTreeMap::<u64,i32>::new();
    for unit in brain.census.units.iter().filter(|u|brain.census.main_available(u)){
        if let Some(target)=brain.ordinary.fronts.get(&unit.entity_id){
            let points=strength.entry(*target).or_default();
            *points=points.saturating_add(unit.points.max(0));
        }
    }
    brain.ordinary.groups.iter().filter_map(|(&id,front)|{
        let cell=obs.observed_object_cell(id)?;
        if !obs.visible_enemy_contains(id)||!obs.is_hostile(id){return None;}
        Some((id,cell,front.required.max(1),strength.get(&id).copied().unwrap_or(0)))
    }).collect()
}

/// Live operation projection for specialist consumers. A hidden remembered
/// id must not become an attack, transport or superweapon target.
pub(in crate::sim::strategy::assist) fn front_targets(
    brain:&AssistBrain,obs:&Observation<'_>)->Vec<(u64,(u16,u16))> {
    brain.ordinary.groups.keys().filter_map(|&id|{
        let cell=obs.observed_object_cell(id)?;
        (obs.is_cell_visible(cell.0,cell.1) && obs.is_hostile(id)).then_some((id,cell))
    }).collect()
}

pub(in crate::sim::strategy::assist) fn has_live_front(
    brain:&AssistBrain,obs:&Observation<'_>)->bool {
    brain.ordinary.groups.keys().any(|&id|obs.observed_object_cell(id)
        .is_some_and(|cell|obs.is_cell_visible(cell.0,cell.1)&&obs.is_hostile(id)))
}

fn in_role(brain:&AssistBrain,role:squads::Role,actor:u64)->bool {
    brain.squads.squad(role).is_some_and(|s|s.members.contains(&actor))
}

fn owner_eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool {
    let id=u.entity_id;
    obs.forces_enabled() && u.traits.combat && u.controllable() && !u.in_service()
        && u.points>0 && !u.traits.yard_maker && !u.traits.harvester && !u.traits.irreplaceable
        && !brain.census.exclusive.contains(&id) && !brain.census.detached.contains(&id)
        && targets::ground_fighter(u,rules,obs)
        && !u.traits.suicide && !u.traits.scout && !u.traits.captures
        && !brain.joint_ops.reserves(id)
        && brain.tracked.tasks.get(id).is_none()
        && !in_role(brain,squads::Role::Scout,id)
        && !in_role(brain,squads::Role::Harass,id)
        && !brain.census.factory_handoffs.contains_key(&id)
        && !super::charge_member(brain,obs.tick(),id)
        && !(brain.blackout.is_some() && in_role(brain,squads::Role::Attack,id))
        && !brain.charge_released.contains_key(&id)
        && matches!(doctrine::actor_duty(rules,obs,id),
            Some(doctrine::Duty::Line|doctrine::Duty::TankHunter|doctrine::Duty::Marksman))
        && obs.object_type(rules,u.type_id).is_some_and(|ty|
            (!u.traits.carries || ty.gunner) && !ty.disguise_when_still)
        && fire_support::support_reach(rules,obs,u)<7
}

fn eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool {
    brain.census.main_available(u) && owner_eligible(brain,rules,obs,u)
}

fn release_primary(brain:&mut AssistBrain,actor:u64,target:u64) {
    if brain.tracked.primary_goal(actor)==Some(Goal::Attack{target}) {
        brain.tracked.forget_primary(actor);
        if brain.tracked.live_intent(brain.last_tick,actor)
            .is_some_and(|(kind,id)|kind==TrackedKind::Attack && id==Some(target))
        {brain.tracked.void(actor,TrackedKind::Attack);}
    }
}

/// The roster is a partition, not a second strength ledger. Run before the
/// old issuers, then again after the specialist loans/readiness update.
pub(in crate::sim::strategy::assist) fn observe(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
) {
    let roster:BTreeSet<_>=brain.census.units.iter()
        .filter(|u|eligible(brain,rules,obs,u)
            || brain.ordinary.roster.contains(&u.entity_id) && owner_eligible(brain,rules,obs,u))
        .map(|u|u.entity_id).collect();
    let departed:Vec<_>=brain.ordinary.jobs.keys().filter(|id|!roster.contains(id))
        .copied().collect();
    for id in departed {
        if let Some(job)=brain.ordinary.jobs.remove(&id) {
            release_primary(brain,id,job.target);
        }
    }
    // Old ordinary intentions do not inherit ownership at the partition
    // boundary. Keep genuine temporary or specialist work intact.
    let entered:Vec<_>=roster.difference(&brain.ordinary.roster).copied().collect();
    for id in entered {
        if brain.tracked.live_intent(obs.tick(),id).is_none_or(|(kind,_)|
            matches!(kind,TrackedKind::Attack|TrackedKind::AttackMove|
                TrackedKind::Move|TrackedKind::Guard))
            && brain.tracked.paused_override(id).is_none()
        {
            brain.tracked.forget_primary(id);
            for kind in [TrackedKind::Attack,TrackedKind::AttackMove,
                TrackedKind::Move,TrackedKind::Guard] {brain.tracked.void(id,kind);}
        }
    }
    brain.ordinary.returning.retain(|id,_|roster.contains(id));
    brain.ordinary.fronts.retain(|id,_|roster.contains(id));
    brain.ordinary.gathering.retain(|id,_|roster.contains(id));
    brain.ordinary.roster=roster;
    brain.ordinary.deliveries.retain(|id,(target,until)|obs.tick()<*until
        && obs.owns_object(*id) && !obs.owned_by_hand(*id) && !obs.owns_object(*target));
    if obs.tick()%PLAN==0 {
        let roster=&brain.ordinary.roster;
        let now=obs.tick();
        brain.ordinary.retry.retain(|(id,_),until|roster.contains(id) && now<*until);
    }
    if brain.ordinary.roster.is_empty() {
        brain.ordinary.focus=None;
        brain.ordinary.groups.clear();
        brain.ordinary.fronts.clear();
        brain.ordinary.gathering.clear();
        brain.ordinary.last_plan=None;
    }
}

fn allowed(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool {
    !obs.visible_enemy_invulnerable(e.entity_id)
        && !orders::reclamation_reserved(rules,obs,&brain.census,&brain.tracked,e)
        && obs.visible_liberation_target(e.entity_id).is_none()
}

fn ready(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool {
    !obs.out_of_ammo(u.entity_id)
        && obs.engage(rules,u.entity_id,e.entity_id)==Engage::Ready
        && obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
}

fn blocked(brain:&AssistBrain,now:u64,actor:u64,target:u64)->bool {
    brain.ordinary.retry.get(&(actor,target)).is_some_and(|until|now<*until)
}

fn route_possible(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool {
    let id=u.entity_id;
    if !obs.can_contribute_attack(rules,id,e.entity_id) || !obs.can_engage(rules,id,e.entity_id) {
        return false;
    }
    if ready(rules,obs,u,e) {
        return tactics::psychic_immune(rules,obs,id)
            || tactics::controller_covering(rules,obs,u.cell).is_none();
    }
    if obs.is_deployed(id) || !targets::unit_target_reachable(&e,u,rules,obs) {return false;}
    (tactics::psychic_immune(rules,obs,id)
        || tactics::controller_covering_path(rules,obs,u.cell,e.cell).is_none())
        && isolated_battery_approach(rules,obs,id,u.cell,e.cell).is_none()
        && tactics::lethal_approach(rules,obs,id,u.cell,e.cell).is_none()
}

fn route_ok(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool {
    route_possible(rules,obs,u,e)
        && (!tactics::unfavourable_direct_trade(rules,obs,u.entity_id,e.entity_id)
            || tactics::supported_direct_trade(&brain.census,rules,obs,u.entity_id,e.entity_id,u.cell))
}

/// Live long-range/control batteries retain the specialist owner. Short
/// conventional guns and genuinely unpowered guns are ordinary objectives
/// when the shared native/route and final safety checks admit them.
fn ordinary_target(rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool {
    obs.object_type(rules,e.type_id).is_some_and(|ty|
        !super::super::siege_counter::dangerous_battery(rules,ty)
        || !obs.visible_enemy_building_operational(rules,e.entity_id)
        || (super::super::siege_counter::battery_reach(rules,ty)<7
            && tactics::actor_control_reach(rules,obs,e.entity_id).is_none()))
}

/// A threat to the actual economy/yard gets local defenders, not a remote
/// all-map recall. Current sight only.
fn home_threat(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool {
    super::super::convergence::mobile_threat(rules,obs,&e)
        && (super::super::convergence::near_income(&brain.census,e.cell)
            || brain.census.yard_cells.iter().any(|at|cell_distance(*at,e.cell)<=14))
}

fn offensive_allowed(brain:&AssistBrain)->bool {
    !brain.director.under_attack_now() && !brain.director.recovering_under_fire()
        && !brain.mobilization.active()
        && brain.blackout.is_none()
}

fn attacking(brain:&AssistBrain,id:u64)->bool {
    // Ordinary eligibility already excludes Scout/Harass and specialist
    // loans. A new mobile combatant need not wait for a squad rebuild.
    !in_role(brain,squads::Role::Defend,id)
}

/// A remote conventional cohort may keep local work instead of being
/// recalled to a single central fist (including units that have just moved
/// by a native transport or teleport). Real home raids still keep priority.
fn remote_contact(brain:&AssistBrain,obs:&Observation<'_>,u:&Unit)->bool {
    !brain.director.under_attack_now()
        &&brain.census.base_cell.is_some_and(|home|cell_distance(home,u.cell)>24)
        &&!obs.visible_enemies_in_box(u.cell,CONTACT as u16).is_empty()
}

/// A distant, already advancing cohort is not a home reserve. The actual
/// ownership filters (hand, specialists, recovery, script) still run first.
fn established_remote_front(brain:&AssistBrain,u:&Unit)->bool {
    brain.blackout.is_none()
        && brain.census.base_cell.is_some_and(|home|cell_distance(home,u.cell)>24)
        && brain.ordinary.fronts.get(&u.entity_id).and_then(|id|brain.ordinary.groups.get(id))
            .is_some_and(|front|front.advancing)
}

/// Preserve the operation when a target disappears but its local region
/// still contains a compatible, observed objective. The entity ID is the
/// native attack target, not the entire operation. Do not inherit an old
/// attack receipt for a different object.
fn reanchor_fronts(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    units:&[Unit],visible:&[EnemyEntity])
{
    let live:BTreeSet<_>=visible.iter().map(|e|e.entity_id).collect();
    let old:Vec<_>=brain.ordinary.groups.iter()
        .filter(|(id,_)|!live.contains(*id))
        .map(|(&id,&front)|(id,front)).collect();
    let mut occupied:BTreeSet<_>=brain.ordinary.groups.keys().copied().collect();
    for (id,front) in old {
        let members:Vec<_>=units.iter().filter(|u|
            brain.ordinary.fronts.get(&u.entity_id)==Some(&id)).collect();
        if members.is_empty(){continue;}
        let next=visible.iter().copied().filter(|e|!occupied.contains(&e.entity_id)
            && cell_distance(e.cell,front.cell)<=squads::PUSH_MEET_CELLS
            && allowed(brain,rules,obs,*e) && ordinary_target(rules,obs,*e))
            .filter(|e|members.iter().any(|u|!blocked(brain,obs.tick(),u.entity_id,e.entity_id)
                && obs.can_hurt(rules,u.entity_id,e.entity_id)
                && obs.can_engage(rules,u.entity_id,e.entity_id)))
            .min_by_key(|e|(!brain.asset_ops.clearance_gun(e.entity_id),
                cell_distance(e.cell,front.cell),e.entity_id));
        let Some(next)=next else{continue;};
        let target=next.entity_id;
        occupied.insert(target);
        brain.ordinary.groups.remove(&id);
        brain.ordinary.groups.insert(target,Front{cell:next.cell,..front});
        for assigned in brain.ordinary.fronts.values_mut() {
            if *assigned==id {*assigned=target;}
        }
        for gathering in brain.ordinary.gathering.values_mut() {
            if gathering.0==id {gathering.0=target;}
        }
        let jobs:Vec<_>=brain.ordinary.jobs.iter()
            .filter(|(_,job)|job.target==id).map(|(&actor,_)|actor).collect();
        for actor in jobs {leave_job(brain,actor);}
        if brain.ordinary.focus==Some(id) {brain.ordinary.focus=Some(target);}
        brain.ordinary.last_plan=None;
        log::info!("auto play: stable_u7_region_retarget tick={} old={id} new={target} members={}",
            obs.tick(),members.len());
    }
}

/// A member already farther forward than its rally must not turn back to
/// gather merely because the planner chose a rear-most lead this frame.
fn needs_assembly(front:Front,cell:(u16,u16),target:(u16,u16),already_attacking:bool)->bool {
    !front.advancing || (!already_attacking
        && cell_distance(cell,front.rally)>12
        && cell_distance(cell,target)>CONTACT
        && cell_distance(cell,target)>cell_distance(front.rally,target))
}

fn points(members:&[&Unit])->i32 {
    members.iter().fold(0i32,|sum,u|sum.saturating_add(u.points.max(0)))
}

fn assembled(members:&[&Unit],rally:(u16,u16))->(i32,usize) {
    members.iter().filter(|u|cell_distance(u.cell,rally)<=10)
        .fold((0i32,0usize),|(p,n),u|(p.saturating_add(u.points.max(0)),n+1))
}

fn make_front(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],e:EnemyEntity,members:&[&Unit],required:i32,minimum:usize,
)->Option<Front> {
    let now=obs.tick();
    let old=brain.ordinary.groups.get(&e.entity_id).copied();
    let enough=sufficient(points(members),members.len(),required,minimum);
    // Retain the old assembly point when at least one member still has a
    // safe route. Do not choose a new point merely because a tank moved.
    let stable=old.filter(|f|!f.advancing).filter(|f|members.iter().any(|u|
        orders::reachable(rules,obs,u.entity_id,f.rally)
            && safety::safe_attack_leg(rules,obs,u,f.rally,visible))).map(|f|f.rally);
    let lead=members.iter().take(16).filter(|u|obs.is_ground_walkable(u.cell.0,u.cell.1))
        .max_by_key(|u|(assembled(members,u.cell).0,
            std::cmp::Reverse(cell_distance(u.cell,e.cell)),std::cmp::Reverse(u.entity_id)))
        .copied()?;
    // An advancing post may move forward with the cohort, not oscillate
    // backwards as individual members change position.
    let forward=old.filter(|f|f.advancing && enough
        && cell_distance(lead.cell,e.cell)>=cell_distance(f.rally,e.cell))
        .filter(|f|obs.is_ground_walkable(f.rally.0,f.rally.1))
        .map(|f|f.rally);
    let rally=forward.or(stable).or_else(||
        if safety::safe_attack_leg(rules,obs,lead,lead.cell,visible)
            || (enough && (ready(rules,obs,lead,e) || old.is_some_and(|f|f.advancing))) {
            Some(lead.cell)
        }else{
            safety::local_reset_post(rules,obs,lead,visible,
                brain.census.rally.or(brain.census.base_cell).unwrap_or(lead.cell))
        })?;
    let (local,count)=assembled(members,rally);
    let still_fighting=old.is_some_and(|f|f.advancing)
        &&members.iter().any(|u|obs.attack_target(u.entity_id)==Some(e.entity_id)
            &&ready(rules,obs,u,e)&&route_ok(brain,rules,obs,u,e));
    let advancing=still_fighting||enough&&(old.is_some_and(|f|f.advancing)
        ||sufficient(local,count,required,minimum));
    let (best_assembled,progress)=old.filter(|f|f.rally==rally && !f.advancing)
        .map_or((local,now),|f|(f.best_assembled.max(local),
            if local>f.best_assembled {now}else{f.progress}));
    Some(Front{cell:e.cell,rally,required,minimum,advancing,best_assembled,progress})
}

/// Allocate one non-overlapping force per local defense region. Preserve
/// existing operations first; create another only from uncommitted strength.
/// No maximum front count. The number of *new candidate probes* is bounded
/// per plan, independently of the number of already active operations.
fn plan_fronts(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    units:&[Unit],visible:&[EnemyEntity],
)->(BTreeMap<u64,u64>,BTreeMap<u64,Front>) {
    let now=obs.tick();
    let pool:Vec<_>=units.iter().filter(|u|
        (attacking(brain,u.entity_id)||remote_contact(brain,obs,u)
             || established_remote_front(brain,u)
             || brain.ordinary.deliveries.contains_key(&u.entity_id))
        && !obs.is_deployed(u.entity_id)
        && !brain.ordinary.returning.contains_key(&u.entity_id)).collect();
    let mut assignments=BTreeMap::new();
    let mut groups:BTreeMap<u64,Front>=BTreeMap::new();
    if pool.is_empty(){return (assignments,groups);}
    let by_id:BTreeMap<_,_>=visible.iter().map(|e|(e.entity_id,*e)).collect();
    let live:BTreeSet<_>=visible.iter().map(|e|e.entity_id).collect();
    for (&id,f) in &brain.ordinary.groups {
        if live.contains(&id) || !front_in_fog(brain,obs,id,f)
            || visible.iter().any(|e|cell_distance(e.cell,f.cell)<=squads::PUSH_MEET_CELLS
                && allowed(brain,rules,obs,*e) && ordinary_target(rules,obs,*e))
        {continue;}
        let mut retained=false;
        for u in &pool {
            if brain.ordinary.fronts.get(&u.entity_id)==Some(&id)
                && !blocked(brain,now,u.entity_id,id) {
                assignments.insert(u.entity_id,id);
                retained=true;
            }
        }
        if retained {groups.insert(id,*f);}
    }
    let mut options:Vec<_>=visible.iter().copied().filter(|e|
        allowed(brain,rules,obs,*e) && ordinary_target(rules,obs,*e)).collect();
    let deliveries:BTreeSet<_>=brain.ordinary.deliveries.values().map(|(target,_)|*target).collect();
    options.sort_by_cached_key(|e|(
        !brain.ordinary.groups.contains_key(&e.entity_id),
        !deliveries.contains(&e.entity_id),
        !brain.asset_ops.clearance_gun(e.entity_id),
        pool.iter().map(|u|cell_distance(u.cell,e.cell)).min().unwrap_or(i32::MAX),
        e.entity_id));
    let existing=options.iter().take_while(|e|brain.ordinary.groups.contains_key(&e.entity_id)).count();
    let head=(existing+16).min(options.len());
    let tail=&options[head..];
    let offset=((now/PLAN) as usize).wrapping_mul(8)%tail.len().max(1);
    let mut fallback:Option<(u64,Front,Vec<u64>)>=None;
    let mut attempted=Vec::new();
    // Existing fronts are reviewed before new ones. A first-reviewed front
    // must not borrow the viable roster of another not-yet-reviewed front.
    let mut pending:BTreeSet<_>=options[..existing].iter().map(|e|e.entity_id).collect();
    for e in options[..head].iter().chain(tail.iter().cycle().skip(offset)
        .take(tail.len().min(8))).copied() {
        pending.remove(&e.entity_id);
        let old=brain.ordinary.groups.get(&e.entity_id);
        if groups.values().any(|f|cell_distance(f.cell,e.cell)<=squads::PUSH_MEET_CELLS)
            || (old.is_none() && attempted.iter().any(|at|cell_distance(*at,e.cell)<=6))
        {continue;}
        attempted.push(e.cell);
        // Cheap compatibility before ranking; the expensive native route
        // tests below stop once the necessary strength has been allocated.
        let mut candidates:Vec<_>=pool.iter().copied().filter(|u|
            !assignments.contains_key(&u.entity_id)
                && !brain.ordinary.deliveries.get(&u.entity_id).is_some_and(|(target,_)|
                    *target!=e.entity_id && live.contains(target)
                    && by_id.get(target)
                        .is_some_and(|row|allowed(brain,rules,obs,*row)
                            && route_possible(rules,obs,u,*row)))
                && !brain.ordinary.fronts.get(&u.entity_id).is_some_and(|target|
                    pending.contains(target) && !blocked(brain,now,u.entity_id,*target))
                && !blocked(brain,now,u.entity_id,e.entity_id)
                && obs.can_contribute_attack(rules,u.entity_id,e.entity_id)).collect();
        if candidates.is_empty(){continue;}
        let committed=|u:&Unit|brain.ordinary.deliveries.get(&u.entity_id)
            .is_some_and(|(target,_)|*target==e.entity_id)
            || (brain.ordinary.fronts.get(&u.entity_id)==Some(&e.entity_id)
                && (obs.attack_target(u.entity_id)==Some(e.entity_id)
                    || old.is_some_and(|front|front.advancing)
                        && brain.ordinary.jobs.get(&u.entity_id).is_some_and(|job|
                            job.target==e.entity_id && !job.stalled(now))));
        candidates.sort_by_cached_key(|u|(
            !committed(u),
            brain.ordinary.fronts.get(&u.entity_id)!=Some(&e.entity_id),
            !committed(u) && tactics::unfavourable_direct_trade(rules,obs,u.entity_id,e.entity_id),
            cell_distance(u.cell,e.cell),u.entity_id));
        let required=squads::required_front_points(&brain.census,rules,obs,e.cell);
        // Reserve a modest margin before splitting surplus strength. The
        // actual launch floor stays the common outguns() threshold.
        let allocation_goal=required.saturating_add(required/5);
        // Keep a small coherent minimum when the army can afford it;
        // a tiny starting army may still execute its one viable objective.
        let minimum=old.map_or(if groups.is_empty(){pool.len().min(3)}else{3},
            |f|f.minimum).max(1);
        let mut members=Vec::new();
        let mut strength=0i32;
        for u in candidates {
            if !committed(u) && sufficient(strength,members.len(),allocation_goal,minimum) {break;}
            if !route_possible(rules,obs,u,e) {continue;}
            strength=strength.saturating_add(u.points.max(0));
            members.push(u);
        }
        let Some(front)=make_front(brain,rules,obs,visible,e,&members,required,minimum)
            else{continue;};
        let ids:Vec<_>=members.iter().map(|u|u.entity_id).collect();
        if !front.advancing&&!sufficient(strength,members.len(),required,minimum) {
            // Gather for one otherwise unachievable front if no viable
            // attack exists; do not feed independent understrength probes.
            if fallback.is_none() {fallback=Some((e.entity_id,front,ids));}
            continue;
        }
        for id in ids {assignments.insert(id,e.entity_id);}
        groups.insert(e.entity_id,front);
    }
    if groups.is_empty() {
        if let Some((target,front,ids))=fallback {
            for id in ids {assignments.insert(id,target);}
            groups.insert(target,front);
        }
    }
    // Leftover compatible soldiers reinforce an existing front rather
    // than becoming singleton attacks or being permanently excluded by
    // a fixed distance from its original lead.
    for u in pool {
        if assignments.contains_key(&u.entity_id){continue;}
        let mut choices:Vec<_>=groups.iter().map(|(&id,f)|
            (brain.ordinary.fronts.get(&u.entity_id)!=Some(&id),
                cell_distance(u.cell,f.rally),id)).collect();
        choices.sort_unstable();
        for (_,_,id) in choices {
            if brain.ordinary.deliveries.get(&u.entity_id).is_some_and(|(target,_)|
                *target!=id&&live.contains(target)){continue;}
            if !blocked(brain,now,u.entity_id,id)
                && by_id.get(&id).is_some_and(|e|route_possible(rules,obs,u,*e))
            {
                assignments.insert(u.entity_id,id);
                break;
            }
        }
    }
    // Include actually allocated reinforcements in readiness, without
    // moving an assembling operation's stable post.
    for (&id,front) in &mut groups {
        if !live.contains(&id){continue;}
        let members:Vec<_>=units.iter().filter(|u|assignments.get(&u.entity_id)==Some(&id)).collect();
        let (local,count)=assembled(&members,front.rally);
        if local>front.best_assembled {
            front.best_assembled=local;
            front.progress=now;
        }
        if sufficient(local,count,front.required,front.minimum) {
            front.advancing=true;
        }
    }
    // Preserve suspended members of surviving fronts, but only after
    // computing readiness from actors that can actually act this frame.
    // A temporary hold is not extra usable firepower or a new specialist.
    let ready_ids:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
    for (&id,&target) in &brain.ordinary.fronts {
        if brain.ordinary.roster.contains(&id) && !ready_ids.contains(&id)
            && groups.contains_key(&target) {
            assignments.insert(id,target);
        }
    }
    (assignments,groups)
}

fn formation_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,front:Front,
    visible:&[EnemyEntity])->Option<(u16,u16)> {
    let id=u.entity_id;
    let usable=|cell:(u16,u16)|obs.is_cell_in_playfield(cell.0,cell.1)
        && obs.is_ground_walkable(cell.0,cell.1)
        && orders::reachable(rules,obs,id,cell)
        && safety::safe_attack_leg(rules,obs,u,cell,visible);
    if let Some(cell)=obs.destination(id).filter(|cell|
        cell_distance(*cell,front.rally)<=6 && usable(*cell)) {return Some(cell);}
    let offsets=[(-4,0),(4,0),(0,-4),(0,4),(-3,-3),(-3,3),(3,-3),(3,3),(0,0)];
    offsets.iter().cycle().skip(id as usize%offsets.len()).take(offsets.len())
        .filter_map(|&(dx,dy)|{
            let x=u16::try_from(i32::from(front.rally.0)+dx).ok()?;
            let y=u16::try_from(i32::from(front.rally.1)+dy).ok()?;
            Some((x,y))
        }).find(|cell|usable(*cell))
}

fn assign(brain:&mut AssistBrain,obs:&Observation<'_>,u:&Unit,e:EnemyEntity) {
    let id=u.entity_id;
    let Some(hp)=obs.health(e.entity_id) else{return;};
    if brain.ordinary.jobs.get(&id).is_none_or(|job|job.target!=e.entity_id) {
        brain.ordinary.jobs.insert(id,Job::new(obs.tick(),e.entity_id,hp,
            cell_distance(u.cell,e.cell)));
        log::debug!("auto play: stable_m1_assign tick={} actor={id} target={}",obs.tick(),e.entity_id);
    }
}

fn leave_job(brain:&mut AssistBrain,id:u64) {
    if let Some(job)=brain.ordinary.jobs.remove(&id) {release_primary(brain,id,job.target);}
}

fn return_or_hold(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,u:&Unit,visible:&[EnemyEntity],return_home:bool)->bool
{
    let id=u.entity_id;
    if obs.is_deployed(id) {return false;}
    let home=brain.census.rally.or(brain.census.base_cell);
    if return_home && let Some(post)=home
        && cell_distance(u.cell,post)>12
        && obs.is_ground_walkable(post.0,post.1) && orders::reachable(rules,obs,id,post)
        && safety::safe_leg(&safety::envelopes(rules,obs,id,visible,false),u.cell,post,true)
    {
        if obs.destination(id)==Some(post) {return false;}
        return orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post});
    }
    // Do not repeatedly reset a native idle posture or an in-flight tactical
    // move. Stop is only for an abandoned target, not a universal safety veto.
    if obs.attack_target(id).is_some() {
        return orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            id,TrackedKind::Move,None,None,Goal::Stop);
    }
    if obs.destination(id).is_some() || matches!(u.mission.known(),
        Some(MissionType::Guard|MissionType::AreaGuard)) {return false;}
    orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
        id,TrackedKind::Guard,None,None,Goal::Guard)
}

/// All normal combat requests for the partition end here. The decision rate
/// is staggered per actor, and the native mission advances between reviews.
/// Emergency and specialist orders already in this frame are never stolen.
pub(in crate::sim::strategy::assist) fn run(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
)->bool {
    if brain.ordinary.roster.is_empty() {return false;}
    let now=obs.tick();
    let mut units:Vec<_>=brain.census.units.iter().copied()
        .filter(|u|member(brain,u.entity_id) && eligible(brain,rules,obs,u)).collect();
    if units.is_empty(){return false;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let by_id:BTreeMap<_,_>=visible.iter().map(|e|(e.entity_id,*e)).collect();
    let old_focus=brain.ordinary.focus;
    if offensive_allowed(brain) && brain.ordinary.groups.keys().any(|id|!by_id.contains_key(id)) {
        reanchor_fronts(brain,rules,obs,&units,&visible);
    }
    if !offensive_allowed(brain) {
        // Preserve real operations through a brief strategic pause, but
        // release vanished objectives so scouts can borrow idle actors.
        let keep:BTreeSet<_>=brain.ordinary.groups.iter().filter(|(id,f)|
            by_id.contains_key(*id)||front_in_fog(brain,obs,**id,f))
            .map(|(&id,_)|id).collect();
        brain.ordinary.groups.retain(|id,_|keep.contains(id));
        let groups=&brain.ordinary.groups;
        brain.ordinary.fronts.retain(|_,target|groups.contains_key(target));
        brain.ordinary.focus=old_focus.filter(|id|groups.contains_key(id));
        brain.ordinary.last_plan=None;
    }
    if offensive_allowed(brain)
        && (brain.ordinary.last_plan.is_none_or(|at|now.saturating_sub(at)>=PLAN)
            || brain.ordinary.groups.iter().any(|(&id,f)|
                !by_id.contains_key(&id) && !front_in_fog(brain,obs,id,f)))
    {
        let expired:Vec<_>=brain.ordinary.groups.iter().filter(|(id,f)|
            by_id.contains_key(*id) && !f.advancing && now.saturating_sub(f.progress)>=STALL)
            .map(|(&id,_)|id).collect();
        for target in expired {
            let members:Vec<_>=brain.ordinary.fronts.iter().filter(|(_,t)|**t==target)
                .map(|(&id,_)|id).collect();
            for id in members {
                brain.ordinary.retry.insert((id,target),now.saturating_add(RETRY));
            }
            brain.ordinary.groups.remove(&target);
            brain.ordinary.fronts.retain(|_,t|*t!=target);
            log::info!("auto play: stable_u4_assemble_stall tick={now} target={target}");
        }
        let (mut fronts,mut groups)=plan_fronts(brain,rules,obs,&units,&visible);
        // A temporary Dodge/Kite/deployed posture is not a departure.
        // Do not count these actors as allocated mobile strength, but retain
        // their live regional assignment until the real owner can review it.
        for (&actor,&target) in &brain.ordinary.fronts {
            if fronts.contains_key(&actor)||!brain.ordinary.roster.contains(&actor)
                ||blocked(brain,now,actor,target){continue;}
            let Some(u)=brain.census.unit(actor)else{continue;};
            if eligible(brain,rules,obs,u)&&!obs.is_deployed(actor){continue;}
            let Some(old)=brain.ordinary.groups.get(&target).copied()else{continue;};
            if !by_id.get(&target).is_some_and(|e|allowed(brain,rules,obs,*e))
                &&!front_in_fog(brain,obs,target,&old){continue;}
            fronts.insert(actor,target);
            // Existing mobile assignment determines its own launch state.
            // A paused-only front remains discoverable, not newly launched.
            groups.entry(target).or_insert(old);
        }
        let changed=fronts!=brain.ordinary.fronts || groups.keys().ne(brain.ordinary.groups.keys())
            || groups.iter().any(|(id,f)|brain.ordinary.groups.get(id)
                .is_none_or(|old|old.advancing!=f.advancing));
        brain.ordinary.focus=brain.ordinary.focus.filter(|id|groups.contains_key(id)&&by_id.contains_key(id))
            .or_else(||groups.keys().copied().filter(|id|by_id.contains_key(id)).min_by_key(|id|
                (!brain.asset_ops.clearance_gun(*id),*id)));
        brain.ordinary.deliveries.retain(|id,(target,_)|fronts.get(id).copied()!=Some(*target));
        brain.ordinary.fronts=fronts;
        brain.ordinary.groups=groups;
        brain.ordinary.last_plan=Some(now);
        if changed || now%600==0 {
            let summary:Vec<_>=brain.ordinary.groups.iter().map(|(id,f)|{
                let members=units.iter().filter(|u|brain.ordinary.fronts.get(&u.entity_id)==Some(id));
                let (n,p)=members.fold((0usize,0i32),|(n,p),u|(n+1,p.saturating_add(u.points)));
                (*id,n,p,f.required,f.advancing,f.rally)
            }).collect();
            log::info!("auto play: stable_u4_fronts tick={now} assigned={} roster={} groups={summary:?}",
                brain.ordinary.fronts.len(),units.len());
        }
    }
    if old_focus!=brain.ordinary.focus {
        log::info!("auto play: stable_m1_focus tick={now} old={old_focus:?} new={:?} roster={}",
            brain.ordinary.focus,units.len());
    }
    let focus=brain.ordinary.focus.filter(|_|offensive_allowed(brain))
        .and_then(|id|by_id.get(&id).copied());
    if let Some(e)=focus {
        brain.push_target=Some((e.entity_id,now.saturating_add(PLAN),e.cell));
        brain.push_gate="stable-m1-ordinary";
    } else if offensive_allowed(brain) && brain.siege_charge.is_none() {
        // An ordinary target is not a prerequisite for specialized siege.
        // Advertise a real, currently visible barrier to the existing owner.
        let barrier=visible.iter().filter(|e|allowed(brain,rules,obs,**e)
            && obs.object_type(rules,e.type_id).is_some_and(|ty|
                super::super::siege_counter::dangerous_battery(rules,ty)))
            .filter_map(|e|{
                let distance=units.iter().filter(|u|attacking(brain,u.entity_id)
                    && obs.can_hurt(rules,u.entity_id,e.entity_id))
                    .map(|u|cell_distance(u.cell,e.cell)).min()?;
                let ty=obs.object_type(rules,e.type_id)?;
                Some((distance,e.entity_id,e.cell,
                    super::super::siege_counter::battery_reach(rules,ty)))
            }).min();
        if let Some((_,id,cell,reach))=barrier {
            brain.push_target=Some((id,now.saturating_add(PLAN),cell));
            brain.siege_reach=Some(reach);
        }
    }
    let len=units.len();
    units.rotate_left((now as usize)%len);
    let mut issued=0usize;
    let mut admission:BTreeMap<u64,bool>=BTreeMap::new();
    for u in units.iter().filter(|u|now%REVIEW==u.entity_id%REVIEW) {
        if issued>=super::ADVANCE_ORDERS_PER_FRAME {break;}
        let id=u.entity_id;
        if out.ordered_this_frame(id) || !super::super::mission::owner_ready(brain,obs,id,u.cell) {continue;}
        let native=obs.attack_target(id).and_then(|t|by_id.get(&t).copied())
            .filter(|e|*admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,*e)));
        let native_ready=native.is_some_and(|e|ready(rules,obs,u,e)
            && (route_ok(brain,rules,obs,u,e)
                || tactics::finish_window(rules,obs,id,e.entity_id,u.cell,&visible))
            && !super::super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id));
        let assigned=brain.ordinary.fronts.get(&id).and_then(|t|by_id.get(t).copied())
            .filter(|e|(offensive_allowed(brain) || established_remote_front(brain,u))
                && allowed(brain,rules,obs,*e));
        let front=assigned.and_then(|e|brain.ordinary.groups.get(&e.entity_id).copied());
        // Local native-ready contacts are independent of the strategic
        // target. A directly threatened unit can respond even during a
        // retreat from an unrelated stalled job.
        let mut local_shots=Vec::new();
        for e in obs.visible_enemies_in_box(u.cell,CONTACT as u16) {
            let aims=obs.attack_target(e.entity_id)==Some(id);
            // An ordinary healthy shooter keeps its existing firing cycle;
            // only an immediate threat or a plausible finish may interrupt.
            if native_ready && !aims && u.health_permille>600 {continue;}
            if !ready(rules,obs,u,e)
                || !*admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,e))
            {continue;}
            let normal=route_ok(brain,rules,obs,u,e);
            let finish=(u.health_permille<=600 || !normal)
                && tactics::finish_window(rules,obs,id,e.entity_id,u.cell,&visible);
            if !normal && !finish {continue;}
            local_shots.push(((!aims,!finish,
                !super::super::convergence::mobile_threat(rules,obs,&e),
                tactics::shots_to_finish(rules,obs,id,e.entity_id),
                cell_distance(u.cell,e.cell),e.entity_id),e));
        }
        local_shots.sort_unstable_by_key(|(rank,_)|*rank);
        if let Some((rank,e))=local_shots.first().copied() {
            let emergency=!rank.0;
            let finish=!rank.1;
            // Keep a good native gun cycle, unless a credible finish or a
            // direct threat replaces an unrelated target. No new long chase.
            if (!native_ready || emergency && native.is_none_or(|v|
                    obs.attack_target(v.entity_id)!=Some(id))
                    || finish && native.is_none_or(|v|
                        tactics::shots_to_finish(rules,obs,id,v.entity_id)>1))
                && obs.attack_target(id)!=Some(e.entity_id)
                && (!brain.ordinary.returning.contains_key(&id)||emergency||finish)
                && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Engage,Some(e.entity_id),Some(e.cell),
                    Goal::Attack{target:e.entity_id})
            {
                if emergency||finish {brain.ordinary.returning.remove(&id);}
                // Temporary Engage does not overwrite the strategic Job.
                issued+=1;
                continue;
            }
        }
        // A stalled action returns to a real rear post. A queued Move
        // is not arrival; preserve this phase until observed arrival or
        // a finite deadline, while allowing genuine immediate defence.
        if let Some((post,until))=brain.ordinary.returning.get(&id).copied() {
            let arrived=cell_distance(u.cell,post)<=1;
            let emergency=native_ready && native.is_some_and(|e|
                home_threat(brain,rules,obs,e) || obs.attack_target(e.entity_id)==Some(id));
            if arrived || now>=until || emergency {
                brain.ordinary.returning.remove(&id);
                log::info!("auto play: stable_m1_return_end tick={now} actor={id} arrived={arrived} emergency={emergency}");
                brain.tracked.void(id,TrackedKind::Move);
                if brain.tracked.primary_goal(id)==Some(Goal::Move{cell:post}) {
                    brain.tracked.forget_primary(id);
                }
                if !arrived && !emergency && native_ready
                    && native.is_some_and(|e|blocked(brain,now,id,e.entity_id)) {
                    if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        id,TrackedKind::Move,None,None,Goal::Stop) {issued+=1;}
                    continue;
                }
            } else {
                if !obs.is_deployed(id) && obs.destination(id)!=Some(post)
                    && orders::reachable(rules,obs,id,post)
                    && safety::safe_leg(&safety::envelopes(rules,obs,id,&visible,false),u.cell,post,true)
                    && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
                {issued+=1;}
                continue;
            }
        }
        if let (Some(e),Some(f))=(assigned,front) {
            let assembling=needs_assembly(f,u.cell,e.cell,
                obs.attack_target(id)==Some(e.entity_id));
            if assembling && !native_ready {
                if cell_distance(u.cell,f.rally)>6 && !obs.is_deployed(id) {
                    let old=brain.ordinary.gathering.get(&id).copied()
                        .filter(|(target,_,_,_)|*target==e.entity_id);
                    if let Some((_,post,best,at))=old {
                        let d=cell_distance(u.cell,post);
                        if d<best {
                            brain.ordinary.gathering.insert(id,(e.entity_id,post,d,now));
                        } else if now.saturating_sub(at)>=STALL {
                            brain.ordinary.gathering.remove(&id);
                            brain.ordinary.retry.insert((id,e.entity_id),now.saturating_add(RETRY));
                            brain.ordinary.fronts.remove(&id);
                            leave_job(brain,id);
                            log::info!("auto play: stable_u4_gather_stall tick={now} actor={id} target={}",e.entity_id);
                            continue;
                        }
                        if d>2 && obs.destination(id)==Some(post)
                            && safety::safe_attack_leg(rules,obs,u,post,&visible) {continue;}
                    }
                    if let Some(post)=formation_post(rules,obs,u,f,&visible) {
                        let d=cell_distance(u.cell,post);
                        if old.is_none_or(|(_,old_post,_,_)|old_post!=post) {
                            brain.ordinary.gathering.insert(id,(e.entity_id,post,d,now));
                        }
                        if obs.destination(id)!=Some(post)
                            && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                                id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
                        {issued+=1;}
                    } else if old.is_none() {
                        // No legal post found yet: preserve a bounded
                        // attempt rather than retrying a Stop forever.
                        brain.ordinary.gathering.insert(id,(e.entity_id,f.rally,
                            cell_distance(u.cell,f.rally),now));
                    }
                } else if !f.advancing && obs.attack_target(id).is_some() {
                    brain.ordinary.gathering.remove(&id);
                    if return_or_hold(brain,rules,obs,out,u,&visible,false){issued+=1;}
                } else {brain.ordinary.gathering.remove(&id);}
                continue;
            }
        }
        brain.ordinary.gathering.remove(&id);
        let job=brain.ordinary.jobs.get(&id).copied();
        if let Some(mut job)=job {
            if let Some(e)=by_id.get(&job.target).copied()
                .filter(|e|allowed(brain,rules,obs,*e)) {
                if let Some(hp)=obs.health(e.entity_id) {
                    job.sample(now,hp,cell_distance(u.cell,e.cell));
                    brain.ordinary.jobs.insert(id,job);
                }
                if job.stalled(now) && !native_ready {
                    brain.ordinary.retry.insert((id,job.target),now.saturating_add(RETRY));
                    leave_job(brain,id);
                    log::info!("auto play: stable_m1_stall tick={now} actor={id} target={} distance={}",job.target,job.best_distance);
                    let rear=safety::local_reset_post(rules,obs,u,&visible,
                        brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell));
                    if let Some(post)=rear {
                        brain.ordinary.returning.insert(id,(post,now.saturating_add(180)));
                        if !obs.is_deployed(id)
                            && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                                id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
                        {issued+=1;}
                    } else if !native_ready && return_or_hold(brain,rules,obs,out,u,&visible,false) {
                        issued+=1;
                    }
                    continue;
                }
            } else {leave_job(brain,id);}
        }
        if native_ready {
            // An actual local shot owns its weapon cycle, even if the
            // strategic target changed. Safety still sees the native goal.
            if let Some(e)=native.filter(|v|!blocked(brain,now,id,v.entity_id)
                && brain.ordinary.jobs.get(&id).is_none_or(|j|j.target==v.entity_id)) {
                assign(brain,obs,u,e);
            }
            continue;
        }
        let local=|e:EnemyEntity|cell_distance(u.cell,e.cell)<=CONTACT
            || (cell_distance(u.cell,e.cell)<=HOME_CONTACT && home_threat(brain,rules,obs,e));
        // A ready, legal local target beats an approach to remote scenery.
        // Among local approaches keep the current Job first; do not chase
        // enemies beyond the local boundary just because they once existed.
        let mut options:Vec<_>=visible.iter().copied().filter(|e|local(*e)
            && !blocked(brain,now,id,e.entity_id)
            && *admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,*e))
            && (ready(rules,obs,u,*e)
                || home_threat(brain,rules,obs,*e)
                || obs.attack_target(e.entity_id)==Some(id)))
            .collect();
        options.sort_by_cached_key(|e|(
            !ready(rules,obs,u,*e),
            !home_threat(brain,rules,obs,*e),
            brain.ordinary.jobs.get(&id).is_none_or(|j|j.target!=e.entity_id),
            tactics::shots_to_finish(rules,obs,id,e.entity_id),
            cell_distance(u.cell,e.cell),e.entity_id));
        if let Some(e)=assigned.filter(|e|
            !blocked(brain,now,id,e.entity_id)
                && *admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,*e))) {
            if !options.iter().any(|v|v.entity_id==e.entity_id){options.push(e);}
        }
        let mut selected=None;
        for e in options {
            // Unarmed distant scenery is a group goal, never an excuse
            // for one home defender to chase it. Dangerous batteries may
            // be fired at from a real safe shot; their assault is separate.
            if !ready(rules,obs,u,e) {
                if !ordinary_target(rules,obs,e) {continue;}
                // A new non-defensive local chase still requires actual
                // nearby support, rather than spending the entire force
                // on individual uncoordinated probes.
                if assigned.map(|v|v.entity_id)!=Some(e.entity_id)
                    && !home_threat(brain,rules,obs,e)
                    && obs.attack_target(e.entity_id)!=Some(id)
                {
                    let nearby=units.iter().filter(|v|cell_distance(v.cell,u.cell)<=12)
                        .fold(0i32,|sum,v|sum.saturating_add(v.points));
                    if !squads::outguns(&brain.census,rules,obs,e.cell,nearby){continue;}
                }
            }
            if route_ok(brain,rules,obs,u,e)
                && orders::admits(rules,obs,id,&Goal::Attack{target:e.entity_id})
                && !super::super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id)
            {selected=Some(e);break;}
        }
        if let Some(e)=selected {
            if obs.attack_target(id)==Some(e.entity_id) {
                assign(brain,obs,u,e);
                continue;
            }
            if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Attack,Some(e.entity_id),Some(e.cell),Goal::Attack{target:e.entity_id})
            {
                assign(brain,obs,u,e);
                issued+=1;
            }
        } else {
            // A temporary route refusal or brief house-wide recovery
            // must not turn every active front into an all-map recall.
            if brain.ordinary.fronts.get(&id).is_some_and(|target|
                by_id.contains_key(target) && !blocked(brain,now,id,*target)) {continue;}
            if reobserve_target(brain,obs,id).is_some() {
                // This regional objective is awaiting sight, not an empty
                // front. Recon may borrow an observer from the cohort.
                // Do not generate an unrelated Guard or all-map recall.
                leave_job(brain,id);
                continue;
            }
            leave_job(brain,id);
            let recall=in_role(brain,squads::Role::Defend,id)
                && brain.director.under_attack_now()
                && !remote_contact(brain,obs,u);
            if return_or_hold(brain,rules,obs,out,u,&visible,recall){issued+=1;}
        }
    }
    if now%600==0 {
        let live_fronts=front_targets(brain,obs);
        let visible_uncovered=visible.iter().filter(|e|
            !live_fronts.iter().any(|(_,cell)|cell_distance(*cell,e.cell)<=squads::PUSH_MEET_CELLS))
            .count();
        log::info!("auto play: stable_u5_front_coverage tick={now} visible={} uncovered={} live_fronts={} waiting_observation={} ready={} owned={}",
            visible.len(),visible_uncovered,live_fronts.len(),
            brain.ordinary.groups.keys().filter(|&&id|needs_observation(brain,obs,id)).count(),
            units.len(),brain.ordinary.roster.len());
        log::info!("auto play: stable_m1_command tick={now} roster={} jobs={} focus={:?} retry={} returning={}",
            brain.ordinary.roster.len(),brain.ordinary.jobs.len(),brain.ordinary.focus,
            brain.ordinary.retry.len(),brain.ordinary.returning.len());
    }
    focus.is_some() || issued>0
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn a_cohort_needs_both_strength_and_actual_members() {
        assert!(!sufficient(800,4,1200,3));
        assert!(!sufficient(1500,2,1200,3));
        assert!(sufficient(1200,3,1200,3));
        assert!(sufficient(2000,1,1200,1));
        assert!(!sufficient(0,3,0,3));
    }

    #[test]
    fn command_churn_and_oscillation_are_not_progress() {
        let mut job=Job::new(100,7,500,20);
        job.sample(200,500,21);
        job.sample(300,500,20);
        job.sample(400,600,20);
        assert_eq!(job.progress,100);
        assert!(job.stalled(1000));
    }
    #[test]
    fn actual_approach_or_damage_extends_job() {
        let mut job=Job::new(100,7,500,20);
        job.sample(800,500,19);
        assert!(!job.stalled(1000));
        job.sample(1500,490,19);
        assert!(job.stalled(2400));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u7_front_tests {
    use super::*;
    #[test]
    fn advancing_member_does_not_turn_back_to_a_rear_rally() {
        let front=Front{cell:(90,40),rally:(20,40),required:2000,
            minimum:3,advancing:true,best_assembled:2500,progress:0};
        assert!(!needs_assembly(front,(45,40),(90,40),false));
        assert!(needs_assembly(front,(5,40),(90,40),false));
        assert!(!needs_assembly(front,(5,40),(90,40),true));
        assert!(needs_assembly(Front{advancing:false,..front},(45,40),(90,40),false));
    }
}
