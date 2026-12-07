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

// Experimental only: None preserves the normal planner and log protocol;
// Some(false) is the instrumented legacy control arm.


// Allow one alternative target near a failed probe, not a second accepted
// front. The existing live-front separation and candidate budget still apply.
fn nearby_probe_limit(enabled:bool,attempted:&[(u16,u16)],cell:(u16,u16))->bool{
    let limit=if enabled{2}else{1};
    attempted.iter().filter(|&&at|cell_distance(at,cell)<=6).take(limit).count()>=limit
}

#[derive(Default)]
struct FrontProbeSample{
    quota_skip:usize, group_skip:usize, near_skip:usize, probes:usize,
    alternatives:usize, compatible_pairs:usize, no_compatible:usize,
    route_tested:usize, route_passed:usize, no_front:usize,
    understrength:usize, accepted:usize, alternative_accepted:usize,
}

#[derive(Clone, Copy, Debug)]
struct Job {
    target: u64,
    // Target HP is diagnostic only. Other friendly weapons can lower it;
    // that does not prove this actor travelled or fired.
    best_hp: i32,
    best_distance: i32,
    progress: u64,
    last_cell: (u16,u16),
    progress_cell: (u16,u16),
    last_rearm_start: Option<i32>,
    last_ammo: Option<i32>,
}

/// An assigned front with no admitted Attack has no Job yet. Observe
/// actual closing distance before treating it as a productive reservation.
/// The clock belongs to the actor, not the chosen target: replanning alone
/// cannot clear 900 frames of zero work. This is never a command owner.
#[derive(Clone,Copy,Debug)]
struct Unstarted {
    target:u64,
    best_distance:i32,
    last_cell:(u16,u16),
    progress_cell:(u16,u16),
    progress:u64,
    retargets:u16,
}
impl Unstarted {
    fn new(target:u64,cell:(u16,u16),distance:i32,now:u64)->Self {
        Self {target,best_distance:distance,last_cell:cell,progress_cell:cell,
            progress:now,retargets:0}
    }
    fn stalled(&mut self,target:u64,cell:(u16,u16),target_cell:(u16,u16),now:u64)->bool {
        let distance=cell_distance(cell,target_cell);
        if self.target!=target {
            // A new strategic selection has not made the unit move or fire.
            // When the unit *did* move toward the new objective since the
            // last sample, credit that real step; target churn itself is not
            // progress. Compare both cells to the SAME current target cell.
            if cell!=self.last_cell
                && distance<cell_distance(self.last_cell,target_cell)
                // Repeated one-cell pivots between opposite objectives
                // must not keep an actor on a forever-renewed assignment.
                && cell_distance(cell,self.progress_cell)>=3 {
                self.progress=now;
                self.progress_cell=cell;
            }
            self.target=target;
            self.best_distance=distance;
            self.last_cell=cell;
            self.retargets=self.retargets.saturating_add(1);
        } else {
            // Enemy motion or a changed estimated distance without friendly
            // movement cannot extend the watchdog. No resets for oscillation.
            if cell!=self.last_cell && distance<self.best_distance {
                self.best_distance=distance;
                self.progress=now;
                self.progress_cell=cell;
            }
            self.last_cell=cell;
        }
        now.saturating_sub(self.progress)>=STALL
    }
}

impl Job {
    fn new(now:u64,target:u64,hp:i32,cell:(u16,u16),target_cell:(u16,u16),
        rearm:Option<i32>,ammo:Option<i32>)->Self {
        Self {target,best_hp:hp,best_distance:cell_distance(cell,target_cell),
            progress:now,last_cell:cell,progress_cell:cell,
            last_rearm_start:rearm,last_ammo:ammo}
    }

    /// Only this actor's forward travel or observable weapon activity can
    /// renew its Job. Declining enemy HP is shared combat outcome, not an
    /// individual completion receipt. Compare both actor positions with the
    /// SAME currently observed target cell, so enemy movement is not progress.
    fn sample(&mut self,now:u64,hp:i32,cell:(u16,u16),target_cell:(u16,u16),
        rearm:Option<i32>,ammo:Option<i32>,native_target_matches:bool) {
        let distance=cell_distance(cell,target_cell);
        let own_travel=cell!=self.last_cell
            && distance<cell_distance(self.last_cell,target_cell)
            // Enemy movement may alter the best distance. Require either
            // a new best or a meaningful net displacement from the last
            // credited position; neither is satisfied by a 1-cell wobble.
            && (distance<self.best_distance
                || cell_distance(cell,self.progress_cell)>=3);
        let own_rearm=native_target_matches && rearm.is_some_and(|start|
            self.last_rearm_start.is_some_and(|previous|start>previous));
        let own_ammo=native_target_matches && matches!((self.last_ammo,ammo),
            (Some(before),Some(after)) if before>=0&&after>=0&&after<before);
        if own_travel||own_rearm||own_ammo {self.progress=now;}
        if own_travel {self.progress_cell=cell;}
        self.best_hp=self.best_hp.min(hp);
        self.best_distance=self.best_distance.min(distance);
        self.last_cell=cell;
        self.last_rearm_start=rearm;
        self.last_ammo=ammo;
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

// Conservative starting thresholds, not a measured crossover point.
const FRONT_DISTANCE_MIN_POOL:usize=128;
const FRONT_DISTANCE_MIN_OPTIONS:usize=32;
const FRONT_DISTANCE_MAX_POOL:usize=65_536;
const FRONT_DISTANCE_LEAF:usize=16;
type ScoreCell=(u16,u16);

#[derive(Debug)]
struct FrontDistanceAudit {
    plans:u64, pool_rows:u64, option_rows:u64, queries:u64,
    tree_queries:u64, scan_queries:u64, builds:u64, build_rows:u64,
    build_row_visits:u64, nodes:u64, bounds:u64, distance_checks:u64,
    full_scan_checks:u64, assignments:u64, fronts:u64, digest:u64,
}

impl Default for FrontDistanceAudit {
    fn default()->Self {
        Self{plans:0,pool_rows:0,option_rows:0,queries:0,tree_queries:0,
            scan_queries:0,builds:0,build_rows:0,build_row_visits:0,
            nodes:0,bounds:0,distance_checks:0,full_scan_checks:0,
            assignments:0,fronts:0,digest:0xcbf2_9ce4_8422_2325}
    }
}

impl FrontDistanceAudit {
    fn fold(&mut self,value:u64) {
        for byte in value.to_le_bytes() {
            self.digest=(self.digest^u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn cell(&mut self,cell:ScoreCell) {
        self.fold((u64::from(cell.0)<<16)|u64::from(cell.1));
    }

    fn begin(&mut self,tick:u64,pool:usize) {
        self.plans=self.plans.saturating_add(1);
        self.pool_rows=self.pool_rows.saturating_add(pool as u64);
        self.fold(tick);
        self.fold(pool as u64);
    }

    fn options(&mut self,options:&[EnemyEntity]) {
        self.option_rows=self.option_rows.saturating_add(options.len() as u64);
        self.fold(options.len() as u64);
    }

    fn score(&mut self,e:EnemyEntity,distance:i32,pool:usize,tree:bool) {
        self.queries=self.queries.saturating_add(1);
        self.full_scan_checks=self.full_scan_checks.saturating_add(pool as u64);
        if tree {self.tree_queries=self.tree_queries.saturating_add(1);}
        else {
            self.scan_queries=self.scan_queries.saturating_add(1);
            self.distance_checks=self.distance_checks.saturating_add(pool as u64);
        }
        self.fold(e.entity_id);
        self.cell(e.cell);
        self.fold(distance as u64);
    }

    fn sorted(&mut self,options:&[EnemyEntity]) {
        self.fold(options.len() as u64);
        for e in options {self.fold(e.entity_id);self.cell(e.cell);}
    }

    /// Record the final planned assignments (including retained suspended
    /// members) and all Front fields, not just force or group counts.
    fn finish(&mut self,assignments:&BTreeMap<u64,u64>,fronts:&BTreeMap<u64,Front>) {
        self.assignments=self.assignments.saturating_add(assignments.len() as u64);
        self.fronts=self.fronts.saturating_add(fronts.len() as u64);
        self.fold(assignments.len() as u64);
        for (&actor,&target) in assignments {self.fold(actor);self.fold(target);}
        self.fold(fronts.len() as u64);
        for (&target,front) in fronts {
            self.fold(target);
            self.cell(front.cell);
            self.cell(front.rally);
            self.fold(front.required as u64);
            self.fold(front.minimum as u64);
            self.fold(u64::from(front.advancing));
            self.fold(front.best_assembled as u64);
            self.fold(front.progress);
        }
    }
}

#[derive(Debug)]
struct DistanceNode {
    lo:ScoreCell, hi:ScoreCell,
    start:usize, end:usize,
    children:Option<(usize,usize)>,
}

impl DistanceNode {
    fn lower_bound(&self,cell:ScoreCell)->i32 {
        let dx=self.lo.0.saturating_sub(cell.0).max(cell.0.saturating_sub(self.hi.0));
        let dy=self.lo.1.saturating_sub(cell.1).max(cell.1.saturating_sub(self.hi.1));
        i32::from(dx.max(dy))
    }
}

/// Exact Chebyshev nearest-neighbor projection of the ALREADY eligible
/// ordinary pool, not all own units and not a new information source.
/// A balanced median partition bounds depth even for coincident positions.
/// It is discarded before the planner can change the pool.
struct FrontDistanceIndex {
    cells:Vec<ScoreCell>,
    nodes:Vec<DistanceNode>,
}

impl FrontDistanceIndex {
    fn new(mut cells:Vec<ScoreCell>,audit:&mut FrontDistanceAudit)->Self {
        assert!(!cells.is_empty());
        audit.builds=audit.builds.saturating_add(1);
        audit.build_rows=audit.build_rows.saturating_add(cells.len() as u64);
        let mut nodes=Vec::new();
        Self::build(&mut cells,0,&mut nodes,audit);
        audit.nodes=audit.nodes.saturating_add(nodes.len() as u64);
        Self{cells,nodes}
    }

    fn build(cells:&mut [ScoreCell],start:usize,nodes:&mut Vec<DistanceNode>,
        audit:&mut FrontDistanceAudit)->usize {
        let mut lo=cells[0];
        let mut hi=cells[0];
        for &(x,y) in cells.iter() {
            lo=(lo.0.min(x),lo.1.min(y));
            hi=(hi.0.max(x),hi.1.max(y));
        }
        audit.build_row_visits=audit.build_row_visits.saturating_add(cells.len() as u64);
        let id=nodes.len();
        nodes.push(DistanceNode{lo,hi,start,end:start+cells.len(),children:None});
        if cells.len()>FRONT_DISTANCE_LEAF {
            let mid=cells.len()/2;
            let split_x=hi.0-lo.0>=hi.1-lo.1;
            cells.select_nth_unstable_by_key(mid,|&(x,y)|
                if split_x {(x,y)} else {(y,x)});
            let (left,right)=cells.split_at_mut(mid);
            let a=Self::build(left,start,nodes,audit);
            let b=Self::build(right,start+mid,nodes,audit);
            nodes[id].children=Some((a,b));
        }
        id
    }

    fn bound(&self,id:usize,cell:ScoreCell,audit:&mut FrontDistanceAudit)->i32 {
        audit.bounds=audit.bounds.saturating_add(1);
        self.nodes[id].lower_bound(cell)
    }

    fn visit(&self,id:usize,lower:i32,cell:ScoreCell,best:&mut i32,
        audit:&mut FrontDistanceAudit) {
        // Only a distance value is selected, so equal lower bounds need
        // not be explored for a particular actor's tie-break.
        if lower>=*best{return;}
        let node=&self.nodes[id];
        if let Some((a,b))=node.children {
            let da=self.bound(a,cell,audit);
            let db=self.bound(b,cell,audit);
            let ((a,da),(b,db))=if da<=db {((a,da),(b,db))}else{((b,db),(a,da))};
            self.visit(a,da,cell,best,audit);
            self.visit(b,db,cell,best,audit);
        }else{
            for &at in &self.cells[node.start..node.end] {
                audit.distance_checks=audit.distance_checks.saturating_add(1);
                *best=(*best).min(cell_distance(at,cell));
                if *best==lower {break;}
            }
        }
    }

    fn nearest(&self,cell:ScoreCell,audit:&mut FrontDistanceAudit)->i32 {
        let mut best=i32::MAX;
        let lower=self.bound(0,cell,audit);
        self.visit(0,lower,cell,&mut best,audit);
        best
    }
}

fn use_front_distance(mode:Option<bool>,pool:usize,options:usize)->bool {
    mode==Some(true) && (FRONT_DISTANCE_MIN_POOL..=FRONT_DISTANCE_MAX_POOL).contains(&pool)
        && options>=FRONT_DISTANCE_MIN_OPTIONS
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
    // Assigned front but no accepted Attack yet: actor -> observation clock.
    unstarted:BTreeMap<u64,Unstarted>,
    // Actor -> (front target, lowest observed HP, last operation progress).
    // Deliberate local screening cannot renew an otherwise idle approach
    // indefinitely merely because a partner still has an Attack pointer.
    screen_watch:BTreeMap<u64,(u64,i32,u64)>,
    last_plan:Option<u64>,
    deliveries:BTreeMap<u64,(u64,u64)>,
    distance_audit:FrontDistanceAudit,
    last_front_retry_sample:Option<u64>,
}

pub(in crate::sim::strategy::assist) fn report_distance(brain:&AssistBrain,tick:u64) {
    let Some(enabled)=super::super::front_distance_setting() else{return;};
    let a=&brain.ordinary.distance_audit;
    log::info!("auto play: ap020_front_distance tick={} enabled={} plans={} pool_rows={} option_rows={} queries={} tree_queries={} scan_queries={} builds={} build_rows={} build_row_visits={} nodes={} bounds={} distance_checks={} full_scan_checks={} assignments={} fronts={} plan_digest={:016x}",
        tick,enabled,a.plans,a.pool_rows,a.option_rows,a.queries,a.tree_queries,
        a.scan_queries,a.builds,a.build_rows,a.build_row_visits,a.nodes,a.bounds,
        a.distance_checks,a.full_scan_checks,a.assignments,a.fronts,a.digest);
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

/// A handoff must not restore the old rally after a newer tactical owner
/// finishes. Only retire the exact Attack/Move primary this director issued;
/// another owner's primary, even on the same actor, is left untouched.
fn release_ordinary_lease(brain:&mut AssistBrain,actor:u64) {
    if let Some(target)=brain.ordinary.jobs.get(&actor).map(|j|j.target) {
        release_primary(brain,actor,target);
    }
    let gather=brain.ordinary.gathering.get(&actor).map(|(_,post,_,_)|*post);
    let returning=brain.ordinary.returning.get(&actor).map(|(post,_)|*post);
    for post in [gather,returning].into_iter().flatten() {
        brain.tracked.retire_primary(actor,Goal::Move{cell:post});
    }
}

/// Withdraw a rally Move together with its assembly record; otherwise the
/// generic mission-resume pass may return this soldier to an abandoned post.
fn clear_gathering(brain:&mut AssistBrain,actor:u64)->bool {
    let Some((_,post,_,_))=brain.ordinary.gathering.remove(&actor) else{return false;};
    brain.tracked.retire_primary(actor,Goal::Move{cell:post});
    true
}

pub(in crate::sim::strategy::assist) fn forget_actor(brain:&mut AssistBrain,actor:u64) {
    release_ordinary_lease(brain,actor);
    let had=brain.ordinary.roster.remove(&actor)
        | brain.ordinary.jobs.remove(&actor).is_some()
        | brain.ordinary.fronts.remove(&actor).is_some()
        | brain.ordinary.gathering.remove(&actor).is_some()
        | brain.ordinary.unstarted.remove(&actor).is_some()
        | brain.ordinary.screen_watch.remove(&actor).is_some()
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
    brain.tracked.retire_primary(actor,Goal::Attack{target});
}

/// Preserve a real local engagement when a strategic front has changed, but
/// never retain an attack Job for a vanished or superseded target that neither
/// the current native mission nor our front still owns.
fn orphaned_job(job_target:u64,front:Option<u64>,native:Option<u64>,visible:bool)->bool {
    !visible || (front!=Some(job_target) && native!=Some(job_target))
}

fn retire_stalled_job(brain:&mut AssistBrain,now:u64,id:u64,job:Job) {
    brain.ordinary.retry.insert((id,job.target),now.saturating_add(RETRY));
    leave_job(brain,id);
    if brain.ordinary.fronts.get(&id)==Some(&job.target) {
        brain.ordinary.fronts.remove(&id);
        if brain.ordinary.gathering.get(&id).is_some_and(|g|g.0==job.target) {
            clear_gathering(brain,id);
        }
        brain.ordinary.unstarted.remove(&id);
        brain.ordinary.last_plan=None;
    }
    log::info!("auto play: u28_actor_job_stall tick={now} actor={id} target={} distance={} last_progress={}",
        job.target,job.best_distance,job.progress);
}

/// An Outbox proposal is not proof that L2 admitted an Attack, let alone
/// that the unit started it. Only an observed native target starts a Job.
fn native_attack_observed(native:Option<u64>,candidate:u64)->bool {
    native==Some(candidate)
}

/// Work against a separate local threat is useful, but it does not mean
/// the strategic front assigned to this actor has started.
fn native_started_assigned_front(front:Option<u64>,native:Option<u64>)->bool {
    front.is_some() && front==native
}

fn retain_assigned_unstarted(watches:&mut BTreeMap<u64,Unstarted>,
    fronts:&BTreeMap<u64,u64>) {
    watches.retain(|id,_|fronts.contains_key(id));
}

/// When a front failed to issue a real native attack, retire only its
/// exact Attack primary as well as its rally Move. Otherwise the mission
/// resume pass may revive the proposal after the actor has been reassigned.
fn retire_unstarted_front(brain:&mut AssistBrain,now:u64,id:u64,target:u64,distance:i32) {
    brain.ordinary.retry.insert((id,target),now.saturating_add(RETRY));
    brain.ordinary.fronts.remove(&id);
    clear_gathering(brain,id);
    release_primary(brain,id,target);
    let retargets=brain.ordinary.unstarted.remove(&id).map_or(0,|watch|watch.retargets);
    brain.ordinary.last_plan=None;
    log::info!("auto play: u28_unstarted_front_stall tick={now} actor={id} target={target} distance={distance} retargets={retargets}");
}

/// A selected but rejected/deferred Attack must not bypass the same finite
/// watchdog used when target selection yields no legal candidate. This runs
/// before proposing another order; a stale L3 proposal is not a success.
fn watch_unstarted(brain:&mut AssistBrain,now:u64,id:u64,cell:(u16,u16),e:EnemyEntity)->bool {
    if brain.ordinary.jobs.get(&id).is_some_and(|job|job.target==e.entity_id) {
        brain.ordinary.unstarted.remove(&id);
        return false;
    }
    let distance=cell_distance(cell,e.cell);
    let stalled=brain.ordinary.unstarted.entry(id)
        .or_insert_with(||Unstarted::new(e.entity_id,cell,distance,now))
        .stalled(e.entity_id,cell,e.cell,now);
    if !stalled {return false;}
    retire_unstarted_front(brain,now,id,e.entity_id,distance);
    true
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
    // A front member may be recalled while still travelling toward rally,
    // before it ever had an Attack Job. Its Move primary needs handoff too.
    let departed:BTreeSet<_>=brain.ordinary.roster.difference(&roster).copied()
        .chain(brain.ordinary.jobs.keys().filter(|id|!roster.contains(id)).copied())
        .chain(brain.ordinary.gathering.keys().filter(|id|!roster.contains(id)).copied())
        .chain(brain.ordinary.returning.keys().filter(|id|!roster.contains(id)).copied())
        .collect();
    for id in departed {
        release_ordinary_lease(brain,id);
        brain.ordinary.jobs.remove(&id);
        brain.ordinary.unstarted.remove(&id);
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
    brain.ordinary.unstarted.retain(|id,_|roster.contains(id));
    brain.ordinary.screen_watch.retain(|id,_|roster.contains(id));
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
        brain.ordinary.unstarted.clear();
        brain.ordinary.screen_watch.clear();
        brain.ordinary.last_plan=None;
    }
}

fn allowed(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool {
    !obs.visible_enemy_invulnerable(e.entity_id)
        && !orders::active_capture_prize(brain,rules,obs,e)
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

fn route_possible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool {
    let id=u.entity_id;
    if !obs.can_contribute_attack(rules,id,e.entity_id) || !obs.can_engage(rules,id,e.entity_id) {
        return false;
    }
    if ready(rules,obs,u,e) {
        return tactics::psychic_immune(rules,obs,id)
            || (tactics::controller_covering(rules,obs,u.cell).is_none()
                && (!super::super::p3_standoff_enabled()
                    ||brain.safety.known_control_leg(rules,obs,id,u.cell,u.cell,false)))
            || safety::ready_mobile_standoff(brain,rules,obs,id,e.entity_id);
    }
    if obs.is_deployed(id) || !targets::unit_target_reachable(&e,u,rules,obs) {return false;}
    (tactics::psychic_immune(rules,obs,id)
        || tactics::controller_covering_path(rules,obs,u.cell,e.cell).is_none())
        && isolated_battery_approach(rules,obs,id,u.cell,e.cell).is_none()
        && tactics::lethal_approach(rules,obs,id,u.cell,e.cell).is_none()
}

fn route_ok(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool {
    route_possible(brain,rules,obs,u,e)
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

fn remote_depth_allowed(core_at_risk:bool,already_targeting:bool,ready:bool)->bool{
    !core_at_risk||already_targeting||ready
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

/// Carry the assembly clock across rally revisions. Only more *present*
/// fighting strength or recorded closer movement by a current member can
/// extend its deadline; a planning decision on its own is not progress.
fn assembly_progress(old:Option<Front>,local:i32,now:u64,travel_progress:Option<u64>,
    rally:(u16,u16))->(i32,u64)
{
    let Some(previous)=old.filter(|front|!front.advancing) else{return (local,now);};
    // A newly selected rally may instantly count additional stationary units.
    // Replanning changes where we count, not what the army accomplished.
    let genuine_assembly_gain=previous.rally==rally && local>previous.best_assembled;
    let progress=if genuine_assembly_gain {now} else {
        previous.progress.max(travel_progress.filter(|at|*at<=now)
            .unwrap_or(previous.progress))
    };
    (previous.best_assembled.max(local),progress)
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
    // The native route and actual member movement—not a newly picked
    // rally coordinate—are evidence that assembly is improving. Otherwise
    // an unreachable/unstable rally can restart STALL on every PLAN tick.
    // Individual gathering entries update their timestamp only when the
    // unit really closes distance to its recorded destination.
    let travel_progress=members.iter().filter_map(|u|
        brain.ordinary.gathering.get(&u.entity_id).and_then(|&(target,post,_,at)|
            (target==e.entity_id && at<=now && cell_distance(post,rally)<=6)
                .then_some(at))).max();
    let (best_assembled,progress)=assembly_progress(old,local,now,travel_progress,rally);
    Some(Front{cell:e.cell,rally,required,minimum,advancing,best_assembled,progress})
}

/// Allocate one non-overlapping force per local defense region. Preserve
/// existing operations first; create another only from uncommitted strength.
/// No maximum front count. The number of *new candidate probes* is bounded
/// per plan, independently of the number of already active operations.
fn plan_fronts(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    units:&[Unit],visible:&[EnemyEntity],mode:Option<bool>,audit:&mut FrontDistanceAudit,
    retry_mode:Option<bool>,sample:bool,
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
    if mode.is_some(){audit.begin(now,pool.len());}
    if pool.is_empty(){
        if mode.is_some(){audit.options(&[]);audit.sorted(&[]);}
        if sample {
            log::info!("auto play: p33_front_retry tick={now} enabled={} eligible={} pool=0 visible={} options=0 quota_skip=0 group_skip=0 near_skip=0 probes=0 alternatives=0 compatible_pairs=0 no_compatible=0 route_tested=0 route_passed=0 no_front=0 understrength=0 accepted=0 alternative_accepted=0 assigned=0 groups=0",
                retry_mode==Some(true),units.len(),visible.len());
        }
        return (assignments,groups);
    }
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
    if mode.is_some(){audit.options(&options);}
    let index=use_front_distance(mode,pool.len(),options.len()).then(||
        FrontDistanceIndex::new(pool.iter().map(|u|u.cell).collect(),audit));
    options.sort_by_cached_key(|e|{
        let new_front=!brain.ordinary.groups.contains_key(&e.entity_id);
        let not_delivery=!deliveries.contains(&e.entity_id);
        let not_clearance=!brain.asset_ops.clearance_gun(e.entity_id);
        let distance=if let Some(index)=&index {
            index.nearest(e.cell,audit)
        } else {
            pool.iter().map(|u|cell_distance(u.cell,e.cell)).min().unwrap_or(i32::MAX)
        };
        if mode.is_some(){audit.score(*e,distance,pool.len(),index.is_some());}
        (new_front,not_delivery,not_clearance,distance,e.entity_id)
    });
    if mode.is_some(){audit.sorted(&options);}
    // Do not retain spatial scratch into member allocation/route checks.
    drop(index);
    let existing=options.iter().take_while(|e|brain.ordinary.groups.contains_key(&e.entity_id)).count();
    let head=(existing+16).min(options.len());
    let tail=&options[head..];
    let offset=((now/PLAN) as usize).wrapping_mul(8)%tail.len().max(1);
    let mut fallback:Option<(u64,Front,Vec<u64>)>=None;
    let mut attempted=Vec::new();
    let mut receipt=FrontProbeSample::default();
    let profile=doctrine::theater_profile(obs.is_campaign(),brain.census.enemy_houses);
    let new_quota=profile.new_front_quota();
    let mut new_fronts=0usize;
    // Existing fronts are reviewed before new ones. A first-reviewed front
    // must not borrow the viable roster of another not-yet-reviewed front.
    let mut pending:BTreeSet<_>=options[..existing].iter().map(|e|e.entity_id).collect();
    for e in options[..head].iter().chain(tail.iter().cycle().skip(offset)
        .take(tail.len().min(8))).copied() {
        pending.remove(&e.entity_id);
        let old=brain.ordinary.groups.get(&e.entity_id);
        let discretionary=old.is_none()&&!deliveries.contains(&e.entity_id)
            &&!home_threat(brain,rules,obs,e)
            &&!brain.asset_ops.clearance_gun(e.entity_id);
        // Do not suppress a first viable objective or a genuinely urgent
        // local contact. Only prevent this planning pass from scattering
        // surplus troops into too many new voluntary operations.
        if discretionary&&!groups.is_empty()&&new_fronts>=new_quota{
            if sample{receipt.quota_skip+=1;}
            continue;
        }
        if groups.values().any(|f|cell_distance(f.cell,e.cell)<=squads::PUSH_MEET_CELLS){
            if sample{receipt.group_skip+=1;}
            continue;
        }
        if old.is_none() && nearby_probe_limit(retry_mode==Some(true),&attempted,e.cell){
            if sample{receipt.near_skip+=1;}
            continue;
        }
        let alternative=sample && old.is_none()
            && nearby_probe_limit(false,&attempted,e.cell);
        if sample{
            receipt.probes+=1;
            if alternative{receipt.alternatives+=1;}
        }
        attempted.push(e.cell);
        // Cheap compatibility before ranking; the expensive native route
        // tests below stop once the necessary strength has been allocated.
        let mut candidates:Vec<_>=pool.iter().copied().filter(|u|
            !assignments.contains_key(&u.entity_id)
                && !brain.ordinary.deliveries.get(&u.entity_id).is_some_and(|(target,_)|
                    *target!=e.entity_id && live.contains(target)
                    && by_id.get(target)
                        .is_some_and(|row|allowed(brain,rules,obs,*row)
                            && route_possible(brain,rules,obs,u,*row)))
                && !brain.ordinary.fronts.get(&u.entity_id).is_some_and(|target|
                    pending.contains(target) && !blocked(brain,now,u.entity_id,*target))
                && !blocked(brain,now,u.entity_id,e.entity_id)
                && obs.can_contribute_attack(rules,u.entity_id,e.entity_id)).collect();
        if sample{receipt.compatible_pairs+=candidates.len();}
        if candidates.is_empty(){
            if sample{receipt.no_compatible+=1;}
            continue;
        }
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
            if sample{receipt.route_tested+=1;}
            if !route_possible(brain,rules,obs,u,e) {continue;}
            if sample{receipt.route_passed+=1;}
            strength=strength.saturating_add(u.points.max(0));
            members.push(u);
        }
        let Some(front)=make_front(brain,rules,obs,visible,e,&members,required,minimum)
            else{
                if sample{receipt.no_front+=1;}
                continue;
            };
        let ids:Vec<_>=members.iter().map(|u|u.entity_id).collect();
        if !front.advancing&&!sufficient(strength,members.len(),required,minimum) {
            if sample{receipt.understrength+=1;}
            // Gather for one otherwise unachievable front if no viable
            // attack exists; do not feed independent understrength probes.
            if fallback.is_none() {fallback=Some((e.entity_id,front,ids));}
            continue;
        }
        for id in ids {assignments.insert(id,e.entity_id);}
        groups.insert(e.entity_id,front);
        if sample{
            receipt.accepted+=1;
            if alternative{receipt.alternative_accepted+=1;}
        }
        if discretionary{new_fronts+=1;}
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
    let pool_len=pool.len();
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
                && by_id.get(&id).is_some_and(|e|route_possible(brain,rules,obs,u,*e))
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
    if sample{
        log::info!("auto play: p33_front_retry tick={now} enabled={} eligible={} pool={} visible={} options={} quota_skip={} group_skip={} near_skip={} probes={} alternatives={} compatible_pairs={} no_compatible={} route_tested={} route_passed={} no_front={} understrength={} accepted={} alternative_accepted={} assigned={} groups={}",
            retry_mode==Some(true),units.len(),pool_len,visible.len(),options.len(),
            receipt.quota_skip,receipt.group_skip,receipt.near_skip,receipt.probes,
            receipt.alternatives,receipt.compatible_pairs,receipt.no_compatible,
            receipt.route_tested,receipt.route_passed,receipt.no_front,receipt.understrength,
            receipt.accepted,receipt.alternative_accepted,assignments.len(),groups.len());
    }
    (assignments,groups)
}

fn screen_geometry(screen:(u16,u16),gun:(u16,u16),target:(u16,u16))->bool{
    let separation=cell_distance(screen,gun);
    (2..=8).contains(&separation)
        &&cell_distance(screen,target)<cell_distance(gun,target)
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap006_screen_is_local_and_expires_without_operation_progress(){
    assert!(screen_geometry((14,20),(10,20),(25,20)));
    assert!(!screen_geometry((6,20),(10,20),(25,20)));
    assert!(!screen_geometry((22,20),(10,20),(25,20)));
    let mut watch=(9,500,0);
    assert!(screen_progress(&mut watch,9,500,449));
    assert!(!screen_progress(&mut watch,9,500,450));
    assert!(screen_progress(&mut watch,9,450,500));
    assert!(!screen_progress(&mut watch,9,450,950));
}

fn screen_progress(watch:&mut (u64,i32,u64),target:u64,hp:i32,now:u64)->bool{
    if watch.0!=target{*watch=(target,hp,now);}
    else if hp<watch.1{watch.1=hp;watch.2=now;}
    now.saturating_sub(watch.2)<450
}

/// At most two tanks per already advancing front. Read real friendly guns
/// and the same visible target; do not make all short-range vehicles wait
/// for a nominal artillery class or an unrelated battle across the map.
fn screen_assignments(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&Outbox,units:&[Unit],by_id:&BTreeMap<u64,EnemyEntity>)->BTreeMap<u64,u64>{
    let mut guns=BTreeMap::<u64,Vec<(u16,u16)>>::new();
    if brain.ordinary.groups.is_empty(){return BTreeMap::new();}
    let mut safety_checks=0usize;
    for gun in brain.census.units.iter().filter(|u|
        brain.census.main_available(u)&&u.health_permille>=650
        &&super::super::census::ground_combatant(rules,obs,u)
        &&u.mission.known()==Some(MissionType::Attack)
        &&!out.ordered_this_frame(u.entity_id)){
        let Some(target)=obs.attack_target(gun.entity_id)else{continue;};
        if !brain.ordinary.groups.get(&target).is_some_and(|f|f.advancing)
            ||!by_id.contains_key(&target)
            ||guns.get(&target).is_some_and(|g|g.len()>=4)
            ||fire_support::support_reach(rules,obs,gun)<7
            ||obs.out_of_ammo(gun.entity_id){continue;}
        if safety_checks>=24{break;}
        safety_checks+=1;
        if !safety::firing_here(rules,obs,gun,target){continue;}
        guns.entry(target).or_default().push(gun.cell);
    }
    if guns.is_empty(){return BTreeMap::new();}
    let mut candidates=BTreeMap::<u64,Vec<(i32,u64)>>::new();
    for u in units.iter().filter(|u|u.slot==super::super::census::Slot::Vehicle
        &&u.health_permille>=600&&fire_support::ground_screen(rules,obs,u)){
        let id=u.entity_id;
        let Some(target)=brain.ordinary.fronts.get(&id).copied()else{continue;};
        let Some(e)=by_id.get(&target)else{continue;};
        let Some(posts)=guns.get(&target)else{continue;};
        if ready(rules,obs,u,*e)||!attacking(brain,id)
            ||blocked(brain,obs.tick(),id,target){continue;}
        let Some(distance)=posts.iter().filter(|&&gun|screen_geometry(u.cell,gun,e.cell))
            .map(|&gun|cell_distance(u.cell,gun)).min()else{continue;};
        candidates.entry(target).or_default().push((distance,id));
    }
    let mut assigned=BTreeMap::new();
    for (target,mut actors) in candidates{
        actors.sort_unstable();
        for (_,id) in actors.into_iter().take(2){assigned.insert(id,target);}
    }
    assigned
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
        // A real native target supersedes an old strategic job; only
        // retire the old primary if it is still that exact Attack.
        if let Some(old)=brain.ordinary.jobs.get(&id).map(|j|j.target) {
            release_primary(brain,id,old);
        }
        brain.ordinary.jobs.insert(id,Job::new(obs.tick(),e.entity_id,hp,
            u.cell,e.cell,obs.own_rearm_start(id),obs.own_ammo(id)));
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
                clear_gathering(brain,id);
                brain.ordinary.unstarted.remove(&id);
                // A failed gathering reservation must not leave a phantom
                // Attack primary. Preserve a shooter already firing legally.
                let still_shooting=units.iter().any(|u|u.entity_id==id
                    // Being capable of shooting is not the same as actually
                    // executing this front's native Attack mission.
                    && obs.attack_target(id)==Some(target)
                    && by_id.get(&target).is_some_and(|e|ready(rules,obs,u,*e)));
                if !still_shooting && brain.ordinary.jobs.get(&id)
                    .is_some_and(|job|job.target==target) {leave_job(brain,id);}
            }
            brain.ordinary.groups.remove(&target);
            brain.ordinary.fronts.retain(|_,t|*t!=target);
            log::info!("auto play: stable_u4_assemble_stall tick={now} target={target}");
        }
        let mode=super::super::front_distance_setting();
        let mut audit=std::mem::take(&mut brain.ordinary.distance_audit);
        let retry_mode=super::super::p3_front_retry_setting();
        let sample=retry_mode.is_some() && brain.ordinary.last_front_retry_sample
            .is_none_or(|at|at/600!=now/600);
        if sample{brain.ordinary.last_front_retry_sample=Some(now);}
        let (mut fronts,mut groups)=plan_fronts(brain,rules,obs,&units,&visible,mode,&mut audit,retry_mode,sample);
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
        if mode.is_some(){audit.finish(&fronts,&groups);}
        brain.ordinary.distance_audit=audit;
        let changed=fronts!=brain.ordinary.fronts || groups.keys().ne(brain.ordinary.groups.keys())
            || groups.iter().any(|(id,f)|brain.ordinary.groups.get(id)
                .is_none_or(|old|old.advancing!=f.advancing));
        brain.ordinary.focus=brain.ordinary.focus.filter(|id|groups.contains_key(id)&&by_id.contains_key(id))
            .or_else(||groups.keys().copied().filter(|id|by_id.contains_key(id)).min_by_key(|id|
                (!brain.asset_ops.clearance_gun(*id),*id)));
        brain.ordinary.deliveries.retain(|id,(target,_)|fronts.get(id).copied()!=Some(*target));
        brain.ordinary.fronts=fronts;
        brain.ordinary.groups=groups;
        // Retargeted fronts must not keep phantom jobs from a previous
        // objective. A currently observed native local fight is kept until
        // it ends, even when the strategic front has since changed.
        let detached:Vec<_>=brain.ordinary.jobs.iter().filter_map(|(&actor,job)|{
            let live=by_id.get(&job.target).is_some_and(|e|allowed(brain,rules,obs,*e));
            orphaned_job(job.target,brain.ordinary.fronts.get(&actor).copied(),
                obs.attack_target(actor),live).then_some(actor)
        }).collect();
        for actor in detached {leave_job(brain,actor);}
        // Watch *actors*, not target IDs. A front change without actual
        // movement/attack cannot restart the no-start clock. A true departure
        // from ordinary duty is still retired by observe()/forget_actor().
        retain_assigned_unstarted(&mut brain.ordinary.unstarted,&brain.ordinary.fronts);
        let abandoned_gathers:Vec<u64>=brain.ordinary.gathering.iter()
            .filter_map(|(&id,&(target,_,_,_))|
                (brain.ordinary.fronts.get(&id)!=Some(&target)).then_some(id))
            .collect();
        for id in abandoned_gathers {clear_gathering(brain,id);}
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
    let screen_candidates=if offensive_allowed(brain){
        screen_assignments(brain,rules,obs,out,&units,&by_id)
    }else{BTreeMap::new()};
    let len=units.len();
    units.rotate_left((now as usize)%len);
    let mut issued=0usize;
    let mut admission:BTreeMap<u64,bool>=BTreeMap::new();
    for u in units.iter().filter(|u|now%REVIEW==u.entity_id%REVIEW) {
        // The issuing budget limits commands, not observation: otherwise
        // every actor after a full budget can evade all progress clocks.
        let capacity_full=issued>=super::ADVANCE_ORDERS_PER_FRAME;
        let id=u.entity_id;
        // Observe our own progress even when a higher-priority tactical
        // proposal temporarily owns this frame. Skipping the whole actor
        // previously froze both Job and no-start clocks indefinitely.
        if let Some(mut job)=brain.ordinary.jobs.get(&id).copied()
            && let Some(e)=by_id.get(&job.target).copied()
            && let Some(hp)=obs.health(job.target) {
            job.sample(now,hp,u.cell,e.cell,obs.own_rearm_start(id),obs.own_ammo(id),
                native_attack_observed(obs.attack_target(id),job.target));
            brain.ordinary.jobs.insert(id,job);
        }
        let already_ordered=capacity_full || out.ordered_this_frame(id);
        let owner_ready=!already_ordered
            && super::super::mission::ordinary_ready(brain,obs,id,u.cell);
        if !owner_ready {
            if let Some(job)=brain.ordinary.jobs.get(&id).copied()
                && job.stalled(now) {
                // Retire the old lease without overwriting the tactical
                // command already chosen for this actor this frame.
                retire_stalled_job(brain,now,id,job);
            }
            if let Some(e)=brain.ordinary.fronts.get(&id)
                .and_then(|target|by_id.get(target).copied())
                && brain.ordinary.groups.get(&e.entity_id)
                    .is_some_and(|f|f.advancing
                        && !needs_assembly(*f,u.cell,e.cell,
                            obs.attack_target(id)==Some(e.entity_id)))
                && obs.attack_target(id)!=Some(e.entity_id) {
                watch_unstarted(brain,now,id,u.cell,e);
            }
            continue;
        }
        let native=obs.attack_target(id).and_then(|t|by_id.get(&t).copied())
            .filter(|e|*admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,*e)));
        let native_ready=native.is_some_and(|e|ready(rules,obs,u,e)
            && (route_ok(brain,rules,obs,u,e)
                || tactics::finish_window(rules,obs,id,e.entity_id,u.cell,&visible))
            && !super::super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id));
        let assigned=brain.ordinary.fronts.get(&id).and_then(|t|by_id.get(t).copied())
            .filter(|e|(offensive_allowed(brain) || established_remote_front(brain,u))
                &&remote_depth_allowed(brain.board.core_at_risk(),
                    obs.attack_target(id)==Some(e.entity_id),ready(rules,obs,u,*e))
                && allowed(brain,rules,obs,*e));
        let front=assigned.and_then(|e|brain.ordinary.groups.get(&e.entity_id).copied());
        // Keep the strategic assignment. A pronounced bad weapon/armor match
        // may yield to a much better ready mobile contact, not a new chase.
        let weak=if tactics::uca_enabled() && native_ready && u.health_permille>600
            && u.mission.known()==Some(MissionType::Attack)
            && !brain.ordinary.returning.contains_key(&id) {
            native.filter(|e|!brain.tracked.recent_native_attack(now,id,e.entity_id))
                .and_then(|e|tactics::weak_native_shot(rules,obs,id,e.entity_id)
                    .filter(|_|!home_threat(brain,rules,obs,e)))
        } else {None};
        // Local native-ready contacts are independent of the strategic
        // target. A directly threatened unit can respond even during a
        // retreat from an unrelated stalled job.
        let mut local_shots=Vec::new();
        for e in obs.visible_enemies_in_box(u.cell,CONTACT as u16) {
            let aims=obs.attack_target(e.entity_id)==Some(id);
            // An ordinary healthy shooter keeps its existing firing cycle;
            // only an immediate threat or a plausible finish may interrupt.
            if native_ready && !aims && u.health_permille>600 && weak.is_none() {continue;}
            if !ready(rules,obs,u,e)
                || !*admission.entry(e.entity_id).or_insert_with(||allowed(brain,rules,obs,e))
                || super::super::advanced::protect_controlled_friend(brain,rules,obs,id,e.entity_id)
            {continue;}
            let better=weak.is_some_and(|old|!blocked(brain,now,id,e.entity_id)
                && tactics::better_ready_contact(rules,obs,id,e.entity_id,old));
            if native_ready && !aims && u.health_permille>600 && !better {continue;}
            let normal=route_ok(brain,rules,obs,u,e);
            // A voluntary upgrade must pass the normal route/trade gate;
            // the older emergency/finish exception does not authorize it.
            let better=better && normal;
            let finish=(u.health_permille<=600 || !normal)
                && tactics::finish_window(rules,obs,id,e.entity_id,u.cell,&visible);
            if !normal && !finish {continue;}
            let (slow,volleys)=tactics::local_fire_rank(rules,obs,id,e.entity_id);
            local_shots.push(((!aims,!finish,!better,slow,
                !super::super::convergence::mobile_threat(rules,obs,&e),
                volleys,cell_distance(u.cell,e.cell),e.entity_id),e));
        }
        local_shots.sort_unstable_by_key(|(rank,_)|*rank);
        if let Some((rank,e))=local_shots.first().copied() {
            let emergency=!rank.0;
            let finish=!rank.1;
            let better=!rank.2;
            // Keep a good native gun cycle, unless a credible finish or a
            // direct threat replaces an unrelated target. No new long chase.
            if (!native_ready || emergency && native.is_none_or(|v|
                    obs.attack_target(v.entity_id)!=Some(id))
                    || finish && native.is_none_or(|v|
                        tactics::shots_to_finish(rules,obs,id,v.entity_id)>1)
                    || better)
                && obs.attack_target(id)!=Some(e.entity_id)
                && (!brain.ordinary.returning.contains_key(&id)||emergency||finish)
                && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Engage,Some(e.entity_id),Some(e.cell),
                    Goal::Attack{target:e.entity_id})
            {
                if emergency||finish {brain.ordinary.returning.remove(&id);}
                if better {
                    log::debug!("auto play: ap015_ready_upgrade tick={now} actor={id} old={:?} new={} owner=ordinary-front",native.map(|v|v.entity_id),e.entity_id);
                }
                // Temporary Engage does not overwrite the strategic Job.
                issued+=1;
                continue;
            }
        }
        // A stalled action returns to a real rear post. A queued Move
        // is not arrival; preserve this phase until observed arrival or
        // a finite deadline, while allowing genuine immediate defence.
        if let Some((post,until))=brain.ordinary.returning.get(&id).copied() {
            brain.ordinary.unstarted.remove(&id);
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
                brain.ordinary.unstarted.remove(&id);
                if cell_distance(u.cell,f.rally)>6 && !obs.is_deployed(id) {
                    let old=brain.ordinary.gathering.get(&id).copied()
                        .filter(|(target,_,_,_)|*target==e.entity_id);
                    if let Some((_,post,best,at))=old {
                        let d=cell_distance(u.cell,post);
                        if d<best {
                            brain.ordinary.gathering.insert(id,(e.entity_id,post,d,now));
                        } else if now.saturating_sub(at)>=STALL {
                            clear_gathering(brain,id);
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
                    clear_gathering(brain,id);
                    if return_or_hold(brain,rules,obs,out,u,&visible,false){issued+=1;}
                } else {clear_gathering(brain,id);}
                continue;
            }
        }
        clear_gathering(brain,id);
        if !native_ready
            &&let Some(target)=screen_candidates.get(&id).copied()
            &&let Some(hp)=obs.health(target).filter(|hp|*hp>0)
            &&local_shots.is_empty()
            &&!obs.visible_enemies_in_box(u.cell,8).iter().any(|enemy|
                obs.attack_target(enemy.entity_id)==Some(id)
                    &&obs.can_hurt(rules,enemy.entity_id,id))
            &&safety::safe_attack_leg(rules,obs,u,u.cell,&visible)
        {
            let watch=brain.ordinary.screen_watch.entry(id).or_insert((target,hp,now));
            if screen_progress(watch,target,hp,now){
                // This actor is a bounded local screen, not an unstarted
                // attack. Release only its old ordinary Attack lease.
                leave_job(brain,id);
                brain.ordinary.unstarted.remove(&id);
                if now%600==id%600{
                    log::info!("auto play: ap006_screen_hold tick={now} actor={id} target={target} cell={:?}",u.cell);
                }
                if !matches!(u.mission.known(),Some(MissionType::Guard|MissionType::AreaGuard))
                    ||obs.destination(id).is_some()||obs.attack_target(id).is_some(){
                    if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Guard,None,None,Goal::Guard){issued+=1;}
                }
                continue;
            }
        }
        if let Some(job)=brain.ordinary.jobs.get(&id).copied() {
            if by_id.get(&job.target).is_some_and(|e|allowed(brain,rules,obs,*e)) {
                if job.stalled(now) {
                    retire_stalled_job(brain,now,id,job);
                    // An active native shot cycle belongs to the engine.
                    // Releasing a stale *strategic* lease must not cancel it.
                    if native_ready {continue;}
                    let rear=safety::local_reset_post(rules,obs,u,&visible,
                        brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell));
                    if let Some(post)=rear {
                        brain.ordinary.returning.insert(id,(post,now.saturating_add(180)));
                        if !obs.is_deployed(id)
                            && orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                                id,TrackedKind::Move,None,Some(post),Goal::Move{cell:post})
                        {issued+=1;}
                    } else if return_or_hold(brain,rules,obs,out,u,&visible,false) {
                        issued+=1;
                    }
                    continue;
                }
            } else {leave_job(brain,id);}
        }
        if native_ready {
            // An unrelated local native fight is real useful work, but it
            // does not prove that this actor started its *assigned front*.
            // Keep that front's watchdog rather than laundering it here.
            if native_started_assigned_front(brain.ordinary.fronts.get(&id).copied(),
                native.map(|e|e.entity_id)) {
                brain.ordinary.unstarted.remove(&id);
            }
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
        let mut backup=None;
        let mut examined_after_primary=0usize;
        for e in options {
            // Looking for a spare shot must not turn a formerly first-match
            // decision into an unbounded per-unit scan of all local enemies.
            if selected.is_some() {
                examined_after_primary+=1;
                if examined_after_primary>8 {break;}
            }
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
            {
                if selected.is_none() {selected=Some(e);}
                else if backup.is_none() && ready(rules,obs,u,e) {
                    // Only an already-fireable alternative may survive a
                    // later veto. A second long chase is not a safe fallback.
                    backup=Some(e);
                    break;
                }
            }
        }
        // Observe the assigned front regardless of whether a fresh Attack
        // candidate was selected. Otherwise a perpetually deferred proposal
        // (or a repeatedly failed Outbox admission) never ages out of RC5's
        // unstarted reservation. A native target is actual start evidence.
        if let Some(e)=brain.ordinary.fronts.get(&id).copied()
            .filter(|target|!blocked(brain,now,id,*target))
            .and_then(|target|by_id.get(&target).copied())
        {
            if assigned.is_some_and(|front|front.entity_id==e.entity_id)
                && native_attack_observed(obs.attack_target(id),e.entity_id) {
                // An observed and still-admissible chase is an actual start,
                // even if its weapon cannot fire until the approach ends.
                // The existing Job will then watch distance/health progress.
                assign(brain,obs,u,e);
            }
            if watch_unstarted(brain,now,id,u.cell,e) {continue;}
        }
        if let Some(e)=selected {
            if native_attack_observed(obs.attack_target(id),e.entity_id) {
                if native_started_assigned_front(brain.ordinary.fronts.get(&id).copied(),
                    Some(e.entity_id)) {
                    brain.ordinary.unstarted.remove(&id);
                }
                assign(brain,obs,u,e);
                continue;
            }
            if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Attack,Some(e.entity_id),Some(e.cell),Goal::Attack{target:e.entity_id})
            {
                if let Some(secondary)=backup {
                    out.offer_backup_attack(id,secondary.entity_id,"ordinary-front");
                }
                // This is only an L3 proposal. The board can defer it for
                // command capacity, a duplicate window or native admission.
                // Do not create a Job or reset the no-start clock here.
                issued+=1;
            }
        } else {
            // A temporary route refusal or brief house-wide recovery
            // must not turn every active front into an all-map recall.
            if brain.ordinary.fronts.get(&id).copied().is_some_and(|target|
                by_id.contains_key(&target) && !blocked(brain,now,id,target)) {
                // Already sampled above, even if target selection produced
                // no order. Keep the assigned front only while that lease is
                // still active and within its real-progress deadline.
                continue;
            }
            brain.ordinary.unstarted.remove(&id);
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
        log::info!("auto play: u28_front_unstarted tick={now} actors={}",
            brain.ordinary.unstarted.len());
        // A front reservation is not actual combat. Sample native attack
        // readiness and real destinations, without changing any order.
        let mut with_front=0usize;
        let mut ready_shot=0usize;
        let mut native_move=0usize;
        let mut no_native_work=0usize;
        for unit in &units {
            if !brain.ordinary.fronts.contains_key(&unit.entity_id){continue;}
            with_front+=1;
            if obs.attack_target(unit.entity_id)
                .and_then(|target|by_id.get(&target)).is_some_and(|enemy|
                    ready(rules,obs,unit,*enemy)) {
                ready_shot+=1;
            } else if obs.destination(unit.entity_id)
                .is_some_and(|dest|dest!=unit.cell) {
                native_move+=1;
            } else {
                no_native_work+=1;
            }
        }
        let stale_job_candidates=brain.ordinary.jobs.values()
            .filter(|job|now.saturating_sub(job.progress)>=STALL/2).count();
        let stale_unstarted_candidates=brain.ordinary.unstarted.values()
            .filter(|watch|now.saturating_sub(watch.progress)>=STALL/2).count();
        log::info!("auto play: u28_front_execution tick={now} assigned_available={with_front} native_shot_ready={ready_shot} native_moving={native_move} no_attack_or_move={no_native_work} collecting={} active_fronts={} job_half_stalled={stale_job_candidates} unstarted_half_stalled={stale_unstarted_candidates}",
            brain.ordinary.gathering.len(),brain.ordinary.groups.len());
    }
    focus.is_some() || issued>0
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;

    fn scan_distance(cells:&[ScoreCell],at:ScoreCell)->i32 {
        cells.iter().map(|&cell|cell_distance(cell,at)).min().unwrap_or(i32::MAX)
    }

    #[test]
    fn ap020_p2_front_distance_exact_extreme_coincident_and_randomized() {
        let mut seed=0xcafef00du64;
        let mut next=||{
            seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed>>32) as u16
        };
        for n in [1usize,16,17,127,128,129,1025] {
            let mut cells:Vec<_>=(0..n).map(|_|(next(),next())).collect();
            cells[0]=(0,65535);
            if n>1 {cells[1]=(65535,0);}
            if n>2 {cells[2]=cells[0];}
            let mut a=FrontDistanceAudit::default();
            let index=FrontDistanceIndex::new(cells.clone(),&mut a);
            let mut probes=vec![(0,0),(65535,65535),(65535,0),(0,65535)];
            probes.extend((0..80).map(|_|(next(),next())));
            for cell in probes {
                let before=a.distance_checks;
                assert_eq!(index.nearest(cell,&mut a),scan_distance(&cells,cell));
                assert!(a.distance_checks-before<=n as u64);
            }
            assert_eq!(a.build_rows,n as u64);
            assert_eq!(a.builds,1);
        }
        let cells=vec![(400,600);257];
        let mut a=FrontDistanceAudit::default();
        let index=FrontDistanceIndex::new(cells.clone(),&mut a);
        assert_eq!(index.nearest((500,800),&mut a),200);
        assert_eq!(a.distance_checks,1);
    }

    #[test]
    fn ap020_p2_front_distance_preserves_target_order_and_plan_receipt() {
        let cells:Vec<_>=(0..512).map(|i|((i%32)*16,(i/32)*16)).collect();
        let mut options:Vec<_>=(0..160u64).rev().map(|id|EnemyEntity{
            entity_id:id,type_id:crate::sim::intern::InternedId::default(),
            cell:((id%32) as u16*16+3,(id%20) as u16*16+3)
        }).collect();
        let mut original=options.clone();
        let mut a=FrontDistanceAudit::default();
        let mut b=FrontDistanceAudit::default();
        a.begin(60,cells.len());b.begin(60,cells.len());
        a.options(&options);b.options(&original);
        let index=FrontDistanceIndex::new(cells.clone(),&mut a);
        original.sort_by_cached_key(|e|{
            let d=scan_distance(&cells,e.cell);
            b.score(*e,d,cells.len(),false);
            (e.entity_id%5!=0,e.entity_id%7!=0,e.entity_id%11!=0,d,e.entity_id)
        });
        options.sort_by_cached_key(|e|{
            let d=index.nearest(e.cell,&mut a);
            a.score(*e,d,cells.len(),true);
            (e.entity_id%5!=0,e.entity_id%7!=0,e.entity_id%11!=0,d,e.entity_id)
        });
        assert_eq!(original,options);
        a.sorted(&options);b.sorted(&original);
        let assignments=BTreeMap::from([(7,42),(8,43)]);
        let groups=BTreeMap::from([(42,Front{cell:(20,30),rally:(10,12),
            required:500,minimum:3,advancing:false,best_assembled:200,progress:60})]);
        a.finish(&assignments,&groups);b.finish(&assignments,&groups);
        assert_eq!(a.digest,b.digest);
        assert_eq!(a.full_scan_checks,b.distance_checks);
        assert!(a.distance_checks<b.distance_checks);
        assert_eq!(a.tree_queries,b.scan_queries);
    }

    #[test]
    fn ap020_p2_front_distance_thresholds_and_balanced_capacity() {
        assert!(!use_front_distance(None,200,32));
        assert!(!use_front_distance(Some(false),200,32));
        assert!(!use_front_distance(Some(true),127,32));
        assert!(!use_front_distance(Some(true),128,31));
        assert!(use_front_distance(Some(true),128,32));
        assert!(use_front_distance(Some(true),65536,32));
        assert!(!use_front_distance(Some(true),65537,32));
        let mut a=FrontDistanceAudit::default();
        let index=FrontDistanceIndex::new(vec![(1,1);65536],&mut a);
        assert_eq!(index.nodes.len(),8191);
        assert_eq!(a.build_row_visits,65536*13);
        assert_eq!(index.nearest((65535,65535),&mut a),65534);
        assert_eq!(a.distance_checks,1);
    }

    #[test]
    fn selecting_or_queueing_attack_is_not_a_native_start_receipt() {
        // A winner in Outbox can be deferred later by the control board.
        // Until the native object actually names the target, there is no Job.
        assert!(!native_attack_observed(None,42));
        assert!(!native_attack_observed(Some(41),42));
        let mut clock=Unstarted::new(42,(10,10),30,0);
        for tick in (15..900).step_by(REVIEW as usize) {
            assert!(!clock.stalled(42,(10,10),(40,10),tick));
        }
        assert!(clock.stalled(42,(10,10),(40,10),900));
    }

    #[test]
    fn actual_native_attack_target_starts_job_even_before_shot() {
        assert!(native_attack_observed(Some(42),42));
        let mut clock=Unstarted::new(42,(10,10),30,0);
        // Distinct real movement toward the target is observable progress.
        assert!(!clock.stalled(42,(11,10),(40,10),810));
        assert!(!clock.stalled(42,(11,10),(40,10),1000));
    }

    #[test]
    fn rally_changes_alone_cannot_hide_an_assembly_timeout() {
        let previous=Front{cell:(70,70),rally:(20,20),required:2000,
            minimum:3,advancing:false,best_assembled:1200,progress:100};
        // The replacement rally can be nearer to some static soldiers,
        // but without more assembled strength it is not new movement.
        let (strength,at)=assembly_progress(Some(previous),700,1000,None,(20,20));
        assert_eq!((strength,at),(1200,100));
        assert!(1000u64.saturating_sub(at)>=STALL);
        // A different rally can count more soldiers who never moved.
        // That is a planning artifact, not new assembly progress.
        let (strength,at)=assembly_progress(Some(previous),1600,1000,None,(22,22));
        assert_eq!((strength,at),(1600,100));
        // An invalid future observation must never extend the deadline.
        let (_,at)=assembly_progress(Some(previous),700,1000,Some(1001),(20,20));
        assert_eq!(at,100);
    }

    #[test]
    fn genuine_unit_travel_or_assembly_keeps_a_front_alive() {
        let previous=Front{cell:(70,70),rally:(20,20),required:2000,
            minimum:3,advancing:false,best_assembled:1200,progress:100};
        // This timestamp is written by the owner's distance-decrease
        // check, not by calling the planner again.
        let (_,at)=assembly_progress(Some(previous),700,1000,Some(850),(20,20));
        assert_eq!(at,850);
        assert!(1000u64.saturating_sub(at)<STALL);
        let (strength,at)=assembly_progress(Some(previous),1500,1000,None,(20,20));
        assert_eq!((strength,at),(1500,1000));
    }

    #[test]
    fn assigned_but_never_started_releases_only_after_real_no_progress() {
        let mut watch=Unstarted::new(8,(10,10),30,100);
        assert!(!watch.stalled(8,(10,10),(40,10),999));
        assert!(watch.stalled(8,(10,10),(40,10),1000));
        // A closer observation caused only by enemy movement is not progress.
        assert!(watch.stalled(8,(10,10),(39,10),1001));
        assert!(!watch.stalled(8,(11,10),(40,10),1100));
        assert!(!watch.stalled(8,(10,10),(40,10),1900));
        assert!(watch.stalled(8,(11,10),(40,10),2000));
    }

    #[test]
    fn changing_targets_every_plan_does_not_restart_an_idle_actors_clock() {
        let mut watch=Unstarted::new(8,(10,10),30,100);
        // Every 60 ticks a different visible target wins the planner, but
        // the actor has not moved or acquired a native attack target.
        for tick in (160..=1060).step_by(60) {
            let target=if tick%120==40 {9}else{8};
            assert_eq!(watch.stalled(target,(10,10),(40,10),tick),
                tick.saturating_sub(100)>=STALL);
        }
        assert_eq!(watch.progress,100);
        assert!(watch.retargets>0);
    }

    #[test]
    fn real_approach_to_a_new_target_is_progress_and_replan_keeps_watch() {
        let mut watches=BTreeMap::new();
        watches.insert(7,Unstarted::new(8,(10,10),30,100));
        watches.insert(11,Unstarted::new(8,(10,10),30,100));
        let fronts=BTreeMap::from([(7,9)]);
        retain_assigned_unstarted(&mut watches,&fronts);
        assert_eq!(watches.len(),1);
        let watch=watches.get_mut(&7).unwrap();
        // New front (9), with three cells of real net travel toward it.
        assert!(!watch.stalled(9,(13,10),(40,10),990));
        assert_eq!(watch.progress,990);
        assert!(!watch.stalled(9,(13,10),(40,10),1800));
    }

    #[test]
    fn one_cell_pivots_across_retargets_are_not_permanent_progress() {
        let mut watch=Unstarted::new(8,(10,10),30,100);
        for (tick,target,cell,target_cell) in [
            (200,9,(11,10),(40,10)),
            (300,8,(10,10),(0,10)),
            (400,9,(11,10),(40,10)),
            (500,8,(10,10),(0,10)),
            (600,9,(11,10),(40,10)),
            (700,8,(10,10),(0,10)),
            (800,9,(11,10),(40,10)),
            (900,8,(10,10),(0,10)),
            (1000,9,(11,10),(40,10)),
        ] {
            let expired=watch.stalled(target,cell,target_cell,tick);
            assert_eq!(expired,tick>=1000);
        }
        assert_eq!(watch.progress,100);
    }

    #[test]
    fn release_of_never_started_attack_retires_only_that_primary() {
        let mut brain=AssistBrain::new(1);
        brain.ordinary.fronts.insert(7,8);
        brain.ordinary.unstarted.insert(7,Unstarted::new(8,(10,10),30,0));
        brain.tracked.record_goal(10,7,TrackedKind::Attack,Some(8),Some((40,10)),
            Goal::Attack{target:8});
        retire_unstarted_front(&mut brain,900,7,8,30);
        assert_eq!(brain.tracked.primary_goal(7),None);
        assert!(!brain.ordinary.fronts.contains_key(&7));
        assert_eq!(brain.ordinary.retry.get(&(7,8)),Some(&1800));

        brain.ordinary.fronts.insert(7,8);
        brain.tracked.record_goal(901,7,TrackedKind::Attack,Some(9),Some((42,10)),
            Goal::Attack{target:9});
        retire_unstarted_front(&mut brain,950,7,8,30);
        assert_eq!(brain.tracked.primary_goal(7),Some(Goal::Attack{target:9}));
    }

    #[test]
    fn a_cohort_needs_both_strength_and_actual_members() {
        assert!(!sufficient(800,4,1200,3));
        assert!(!sufficient(1500,2,1200,3));
        assert!(sufficient(1200,3,1200,3));
        assert!(sufficient(2000,1,1200,1));
        assert!(!sufficient(0,3,0,3));
    }

    #[test]
    fn allied_damage_and_enemy_motion_are_not_this_actors_progress() {
        let mut job=Job::new(100,7,500,(10,10),(30,10),Some(15),None);
        job.sample(800,490,(10,10),(29,10),Some(15),None,true);
        job.sample(999,450,(10,10),(28,10),Some(15),None,true);
        assert_eq!(job.best_hp,450); // diagnostic only
        assert_eq!(job.progress,100);
        assert!(job.stalled(1000));
    }

    #[test]
    fn own_fire_cycle_or_ammo_consumption_extends_job_without_enemy_hp() {
        let mut job=Job::new(100,7,500,(10,10),(30,10),Some(15),Some(5));
        job.sample(800,500,(10,10),(30,10),Some(700),Some(5),false);
        assert_eq!(job.progress,100); // fired elsewhere: not this target
        job.sample(820,500,(10,10),(30,10),Some(810),Some(4),true);
        assert_eq!(job.progress,820);
        job.sample(900,500,(10,10),(30,10),Some(810),Some(4),true);
        assert_eq!(job.progress,820); // same countdown never re-credits
        assert!(!job.stalled(1000));
    }

    #[test]
    fn own_approach_counts_but_oscillation_never_resets_deadline() {
        let mut job=Job::new(100,7,500,(10,10),(30,10),None,None);
        job.sample(700,500,(11,10),(30,10),None,None,false);
        assert_eq!(job.progress,700);
        job.sample(800,490,(10,10),(30,10),None,None,false);
        job.sample(900,480,(11,10),(30,10),None,None,false);
        assert_eq!(job.progress,700); // repeated 10<>11 oscillation is not a new best
        job.sample(1000,470,(11,10),(29,10),None,None,false);
        assert_eq!(job.progress,700); // enemy movement alone cannot credit
        assert!(job.stalled(1600));
    }

    #[test]
    fn stale_job_releases_front_and_exact_attack_intent_without_stopping_another() {
        let mut brain=AssistBrain::new(1);
        let actor=7;
        brain.ordinary.fronts.insert(actor,8);
        brain.ordinary.unstarted.insert(actor,Unstarted::new(8,(10,10),20,0));
        brain.tracked.record_goal(0,actor,TrackedKind::Attack,Some(8),Some((30,10)),
            Goal::Attack{target:8});
        let old=Job::new(0,8,500,(10,10),(30,10),None,None);
        brain.ordinary.jobs.insert(actor,old);
        retire_stalled_job(&mut brain,900,actor,old);
        assert!(!brain.ordinary.fronts.contains_key(&actor));
        assert!(!brain.ordinary.jobs.contains_key(&actor));
        assert!(!brain.ordinary.unstarted.contains_key(&actor));
        assert_eq!(brain.ordinary.retry.get(&(actor,8)),Some(&1800));
        assert_eq!(brain.tracked.primary_goal(actor),None);
        // A different owner's newer primary is never removed by retirement.
        brain.ordinary.jobs.insert(actor,old);
        brain.tracked.record_goal(901,actor,TrackedKind::Attack,Some(9),Some((40,10)),
            Goal::Attack{target:9});
        retire_stalled_job(&mut brain,950,actor,old);
        assert_eq!(brain.tracked.primary_goal(actor),Some(Goal::Attack{target:9}));
    }

    #[test]
    fn local_native_fire_does_not_complete_a_different_front() {
        assert!(native_started_assigned_front(Some(9),Some(9)));
        assert!(!native_started_assigned_front(Some(9),Some(8)));
        assert!(!native_started_assigned_front(Some(9),None));
        assert!(!native_started_assigned_front(None,Some(8)));
    }

    #[test]
    fn old_job_is_retired_only_if_neither_front_nor_native_owns_it() {
        assert!(orphaned_job(8,Some(9),None,true));
        assert!(!orphaned_job(8,Some(9),Some(8),true));
        assert!(!orphaned_job(8,Some(8),None,true));
        assert!(orphaned_job(8,Some(8),Some(8),false));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u7_front_tests {
    use super::*;
    #[test]
    fn ap020_r3_remote_depth_preserves_native_work_not_new_chases(){
        assert!(remote_depth_allowed(false,false,false));
        assert!(remote_depth_allowed(true,true,false));
        assert!(remote_depth_allowed(true,false,true));
        assert!(!remote_depth_allowed(true,false,false));
    }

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

#[cfg(all(test,tests_sim_p_s))]
mod p33_front_retry_tests{
    use super::*;

    #[test]
    fn ap020_p3_front_one_bounded_alternative(){
        let first=[(20,20)];
        assert!(nearby_probe_limit(false,&first,(26,26)));
        assert!(!nearby_probe_limit(true,&first,(26,26)));
        assert!(!nearby_probe_limit(false,&first,(27,20)));
        let two=[(20,20),(24,24)];
        assert!(nearby_probe_limit(true,&two,(23,23)));
        assert!(!nearby_probe_limit(true,&two,(40,40)));
        assert!(!nearby_probe_limit(true,&[],(0,0)));
    }

    #[test]
    fn ap020_p3_front_overlap_and_extremes(){
        let attempts=[(0,0),(6,0),(65535,65535)];
        assert!(nearby_probe_limit(true,&attempts,(3,0)));
        assert!(!nearby_probe_limit(true,&attempts,(65535,65535)));
        assert!(nearby_probe_limit(false,&attempts,(65535,65535)));
        assert!(!nearby_probe_limit(false,&attempts,(100,100)));
    }
}
