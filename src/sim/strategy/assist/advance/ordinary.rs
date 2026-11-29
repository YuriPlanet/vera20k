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

#[derive(Debug,Default)]
pub(in crate::sim::strategy::assist) struct Director {
    roster:BTreeSet<u64>,
    jobs:BTreeMap<u64,Job>,
    retry:BTreeMap<(u64,u64),u64>,
    returning:BTreeMap<u64,((u16,u16),u64)>,
    focus:Option<u64>,
    secondary:Option<u64>,
    fronts:BTreeMap<u64,u64>,
    last_plan:Option<u64>,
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

fn in_role(brain:&AssistBrain,role:squads::Role,actor:u64)->bool {
    brain.squads.squad(role).is_some_and(|s|s.members.contains(&actor))
}

fn eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool {
    let id=u.entity_id;
    obs.forces_enabled() && brain.census.main_available(u)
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
        .filter(|u|eligible(brain,rules,obs,u)).map(|u|u.entity_id).collect();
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
    brain.ordinary.roster=roster;
    if obs.tick()%PLAN==0 {
        let roster=&brain.ordinary.roster;
        let now=obs.tick();
        brain.ordinary.retry.retain(|(id,_),until|roster.contains(id) && now<*until);
    }
    if brain.ordinary.roster.is_empty() {
        brain.ordinary.focus=None;
        brain.ordinary.secondary=None;
        brain.ordinary.fronts.clear();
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
        && obs.can_hurt(rules,u.entity_id,e.entity_id)
}

fn blocked(brain:&AssistBrain,now:u64,actor:u64,target:u64)->bool {
    brain.ordinary.retry.get(&(actor,target)).is_some_and(|until|now<*until)
}

fn route_ok(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    e:EnemyEntity)->bool
{
    let id=u.entity_id;
    if !obs.can_hurt(rules,id,e.entity_id) || !obs.can_engage(rules,id,e.entity_id) {
        return false;
    }
    // Distinguish an existing in-range fight from a hypothetical future
    // route to the center of a building. The final safety reviews are not
    // relaxed. A real unsupported light-vehicle duel still belongs to safety.
    if tactics::unfavourable_vehicle_duel(rules,obs,id,e.entity_id)
        && !tactics::armored_support(&brain.census,rules,obs,id,e.entity_id,u.cell)
    {return false;}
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

/// A threat to the actual economy/yard gets local defenders, not a remote
/// all-map recall. Current sight only.
fn home_threat(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool {
    super::super::convergence::mobile_threat(rules,obs,&e)
        && (super::super::convergence::near_income(&brain.census,e.cell)
            || brain.census.yard_cells.iter().any(|at|cell_distance(*at,e.cell)<=14))
}

fn offensive_allowed(brain:&AssistBrain)->bool {
    !brain.director.under_attack_now() && !brain.director.recovering_under_fire()
        && !brain.mobilization.active() && !brain.campaign.economy_resting()
        && brain.blackout.is_none()
}

fn attacking(brain:&AssistBrain,id:u64)->bool {
    in_role(brain,squads::Role::Attack,id)
        || (brain.squads.squad(squads::Role::Attack).is_none()
            && !in_role(brain,squads::Role::Defend,id))
}

/// A remote conventional cohort may keep local work instead of being
/// recalled to a single central fist (including units that have just moved
/// by a native transport or teleport). Real home raids still keep priority.
fn remote_contact(brain:&AssistBrain,u:&Unit,visible:&[EnemyEntity])->bool {
    !brain.director.under_attack_now()
        && brain.census.base_cell.is_some_and(|home|cell_distance(home,u.cell)>24)
        && visible.iter().any(|e|cell_distance(e.cell,u.cell)<=CONTACT)
}

fn select_focus(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    options:&[EnemyEntity],units:&[Unit],visible:&[EnemyEntity],
    preferred:Option<u64>,excluded:&BTreeSet<u64>,other:Option<(u16,u16)>,
)->Option<(u64,Vec<u64>)>
{
    if !offensive_allowed(brain) {return None;}
    let now=obs.tick();
    let attackers:Vec<_>=units.iter().filter(|u|
        !excluded.contains(&u.entity_id)
        && (attacking(brain,u.entity_id)||remote_contact(brain,u,visible))
        && !obs.is_deployed(u.entity_id)
        && !brain.ordinary.returning.contains_key(&u.entity_id)).collect();
    let minimum=if other.is_some(){3}else{1};
    if attackers.len()<minimum {return None;}
    let mut options:Vec<_>=options.iter().copied().filter(|e|
        other.is_none_or(|at|cell_distance(at,e.cell)>=20)).collect();
    options.sort_by_cached_key(|e|(
        preferred!=Some(e.entity_id),
        attackers.iter().map(|u|cell_distance(u.cell,e.cell)).min().unwrap_or(i32::MAX),
        e.entity_id));
    let head=options.len().min(16);
    let tail=&options[head..];
    let offset=(now/PLAN) as usize%tail.len().max(1);
    for e in options[..head].iter().chain(tail.iter().cycle().skip(offset)
        .take(tail.len().min(8))).copied() {
        let lead=attackers.iter().filter(|u|!blocked(brain,now,u.entity_id,e.entity_id)
            && obs.can_hurt(rules,u.entity_id,e.entity_id)
            && targets::unit_target_reachable(&e,u,rules,obs))
            .min_by_key(|u|(cell_distance(u.cell,e.cell),u.entity_id));
        let Some(lead)=lead else{continue;};
        let cohort:Vec<_>=attackers.iter().filter(|u|cell_distance(u.cell,lead.cell)<=16
            && !blocked(brain,now,u.entity_id,e.entity_id)
            && route_ok(brain,rules,obs,u,e)).copied().collect();
        let points=cohort.iter().fold(0i32,|sum,u|sum.saturating_add(u.points));
        if cohort.len()>=minimum && points>0
            && squads::outguns(&brain.census,rules,obs,e.cell,points) {
            return Some((e.entity_id,cohort.iter().map(|u|u.entity_id).collect()));
        }
    }
    None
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
    let old_secondary=brain.ordinary.secondary;
    if !offensive_allowed(brain) {
        brain.ordinary.focus=None;
        brain.ordinary.secondary=None;
        brain.ordinary.fronts.clear();
    }
    else if brain.ordinary.last_plan.is_none_or(|at|now.saturating_sub(at)>=PLAN)
        || old_focus.is_some_and(|id|!by_id.contains_key(&id))
        || old_secondary.is_some_and(|id|!by_id.contains_key(&id))
    {
        // Compute eligible targets once per plan, not inside each cohort scan.
        let candidates:Vec<_>=visible.iter().copied().filter(|e|
            allowed(brain,rules,obs,*e)
                && obs.object_type(rules,e.type_id).is_some_and(|ty|
                    !super::super::siege_counter::dangerous_battery(rules,ty))).collect();
        let primary=select_focus(brain,rules,obs,&candidates,&units,&visible,
            old_focus,&BTreeSet::new(),None);
        let used:BTreeSet<_>=primary.as_ref().into_iter()
            .flat_map(|(_,ids)|ids.iter().copied()).collect();
        let second=primary.as_ref().and_then(|(target,_)|by_id.get(target)).and_then(|e|
            select_focus(brain,rules,obs,&candidates,&units,&visible,
                old_secondary,&used,Some(e.cell)));
        brain.ordinary.focus=primary.as_ref().map(|(id,_)|*id);
        brain.ordinary.secondary=second.as_ref().map(|(id,_)|*id);
        brain.ordinary.fronts.clear();
        for (target,ids) in primary.into_iter().chain(second) {
            brain.ordinary.fronts.extend(ids.into_iter().map(|id|(id,target)));
        }
        brain.ordinary.last_plan=Some(now);
        if old_secondary!=brain.ordinary.secondary {
            log::info!("auto play: stable_u3_fronts tick={now} primary={:?} secondary={:?} assigned={}",
                brain.ordinary.focus,brain.ordinary.secondary,brain.ordinary.fronts.len());
        }
    }
    if old_focus!=brain.ordinary.focus {
        log::info!("auto play: stable_m1_focus tick={now} old={old_focus:?} new={:?} roster={}",
            brain.ordinary.focus,units.len());
    }
    let focus=brain.ordinary.focus.and_then(|id|by_id.get(&id).copied());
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
        let assigned=brain.ordinary.fronts.get(&id).and_then(|t|by_id.get(t).copied());
        // Local native-ready contacts are independent of the strategic
        // target. A directly threatened unit can respond even during a
        // retreat from an unrelated stalled job.
        let mut local_shots=Vec::new();
        for e in visible.iter().copied().filter(|e|cell_distance(u.cell,e.cell)<=CONTACT) {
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
                || super::super::convergence::mobile_threat(rules,obs,e)))
            .collect();
        options.sort_by_cached_key(|e|(
            !ready(rules,obs,u,*e),
            !home_threat(brain,rules,obs,*e),
            brain.ordinary.jobs.get(&id).is_none_or(|j|j.target!=e.entity_id),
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
                if obs.object_type(rules,e.type_id).is_some_and(|ty|
                    super::super::siege_counter::dangerous_battery(rules,ty)) {continue;}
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
            leave_job(brain,id);
            let recall=(!attacking(brain,id) || !offensive_allowed(brain))
                && !remote_contact(brain,u,&visible);
            if return_or_hold(brain,rules,obs,out,u,&visible,recall){issued+=1;}
        }
    }
    if now%600==0 {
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
