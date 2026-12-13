//! Safety belongs to an actor, not to the task that happened to discover danger.
//!
//! This is the last L4 admission check, after the existing per-frame rank
//! arbiter. It uses only currently observed threats and native missions. A
//! rejected task must not be replayed by the mission-resume layer. It does not
//! grant movement, repair, or damage; all resulting goals still go through L2.
use std::collections::{BTreeMap, BTreeSet};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::{Goal, brain::Outbox, intent::Order};
use crate::sim::control::observation::{EnemyEntity, Engage, Observation};
use crate::sim::mission::MissionType;
use crate::sim::command::Command;

use super::{AssistBrain, census::{Slot, Unit}, doctrine, orders, squads::Role,
    tactics, threats::distance, tracked::TrackedKind};

type Cell = (u16, u16);
const CAUTION_FRAMES: u64 = 450;
const RETRY_FRAMES: u64 = 30;
const ABORT_FRAMES: u64 = 90;

#[derive(Debug,Clone,Copy)]
struct RouteFailure {
    reach:i32,
    at:u64,
    clear_since:Option<u64>,
}

#[derive(Debug,Clone,Copy)]
struct SpecialistSample {
    spy:bool,
    cell:Cell,
    hp:u16,
    destination:Cell,
    target:Option<u64>,
    exposed:bool,
}

#[derive(Debug,Clone,Copy)]
struct EscapeLease {
    post:Cell,
    best:i32,
    last_progress:u64,
}

#[derive(Debug,Clone,Copy)]
struct AirFlight {
    target:Option<u64>,
    best:i32,
    progress:u64,
    ammo:i32,
    failed:bool,
}

#[derive(Debug, Default)]
pub(super) struct Director {
    air_flights:BTreeMap<u64,AirFlight>,
    mobile_air_work:super::pilots::AttackWatch,
    pub(super) mobile_air_cursor:usize,
    air_failed:BTreeMap<(crate::sim::intern::InternedId,u64),(Cell,u64)>,
    air_idle_since:Option<u64>,
    air_idle_types:BTreeMap<crate::sim::intern::InternedId,u64>,
    air_last_release:Option<u64>,
    air_sample_at:Option<u64>,
    air_releases:u64,
    air_stalls:u64,
    // Same role and geographic danger, not (actor,target) identity.
    failed_legs:BTreeMap<(bool,Cell),RouteFailure>,
    specialist_samples:BTreeMap<u64,SpecialistSample>,
    wounded: BTreeSet<u64>,
    caution_until: BTreeMap<u64, u64>,
    // A frame-local recovery decision. None means preserve the safe native
    // movement/service/position, not that another task may acquire this unit.
    plans: BTreeMap<u64, Option<Goal>>,
    requested: BTreeMap<u64, (Goal, u64)>,
    repair_visits: BTreeMap<u64,(u64,Cell,u64)>,
    repair_retry_after: BTreeMap<u64,u64>,
    rear_posts: BTreeMap<u64,(Cell,u64)>,
    field_progress: BTreeMap<u64,(u16,u64)>,
    field_retry_after: BTreeMap<u64,u64>,
    orphan_progress: BTreeMap<u64,(Cell,Option<Cell>,u64)>,
    return_jobs: BTreeMap<u64,(Cell,Cell,u64)>,
    return_retry_after: BTreeMap<u64,u64>,
    abandoned: BTreeSet<u64>,
    blocked_at: BTreeMap<u64, u64>,
    // Keep one valid outward leg while it is truly being traversed. L4
    // must not replace the same actor's destination every review just
    // because a threat centroid or rally preference moved by one cell.
    escape_lease:BTreeMap<u64,EscapeLease>,
    escape_failed:BTreeMap<u64,(Cell,u64)>,
    strike_lease:BTreeMap<u64,EscapeLease>,
    strike_failed:BTreeMap<u64,(Cell,u64)>,
    strike_warnings:Vec<crate::sim::control::observation::ObservedStrike>,
    escape_reused:u64,
    escape_stalled:u64,
    idle_front_no_exit:u64,
    idle_control_no_exit:u64,
    idle_specialist_no_exit:u64,
    counter_cohort_rechecked:u64,
    /// Last observed fixed AA type/cell, never a live hidden object read.
    air_batteries: BTreeMap<u64,EnemyEntity>,
    air_intel_at: Option<u64>,
    /// Fixed emitters remain remembered until observation invalidates them.
    control_memory:BTreeMap<u64,FixedControl>,
    control_guns:Vec<(u64,Envelope)>,
    control_observed_at:Option<u64>,
    observed_control_pairs:BTreeSet<(u64,u64)>,
    // Short response priority survives temporary loss of the victim contact.
    // Never supplies a hidden attack target or additional command authority.
    control_response_after:BTreeMap<u64,u64>,
    announced: bool,
}

impl Director {
    /// A persistent casualty is not a reinforcement merely because the
    /// old retreat lease expired. Predict hard-threshold entries before
    /// the recovery pass; the actual pass owns the injury lifecycle.
    pub(super) fn reserved(&self, rules: &RuleSet, obs: &Observation<'_>, unit: &Unit) -> bool {
        if self.wounded.contains(&unit.entity_id) || self.repair_visits.contains_key(&unit.entity_id)
            || self.return_jobs.contains_key(&unit.entity_id)
            || self.abandoned.contains(&unit.entity_id) { return true; }
        (unit.health_permille <= ranked_entry_floor(unit.traits.irreplaceable,obs.own_elite(unit.entity_id))
            || obs.has_parasite(unit.entity_id))
            && ground_recovery_unit(rules, obs, unit)
    }

    pub(super) fn field_retry(&self,actor:u64,now:u64)->bool {
        self.field_retry_after.get(&actor).is_some_and(|end|now<*end)
    }

    pub(super) fn abandon(&mut self,actor:u64) {self.abandoned.insert(actor);}

    /// Existing idle payload capacity must be used before expanding it.
    /// Lack of evidence does not stop the first aircraft purchase.
    pub(super) fn air_purchase_due(&self,now:u64)->bool{
        self.air_idle_since.is_none_or(|at|now.saturating_sub(at)<450)
    }

    pub(super) fn air_capacity_due(&self,now:u64)->bool{
        self.air_purchase_due(now)
            &&self.air_last_release.is_some_and(|at|now.saturating_sub(at)<=900)
    }

    pub(super) fn air_target_allowed(&self,obs:&Observation<'_>,ty:crate::sim::intern::InternedId,
        target:u64,cell:Cell)->bool{
        self.air_failed.get(&(ty,target)).is_none_or(|(old,at)|
            distance(*old,cell)>4||obs.tick().saturating_sub(*at)>=450)
    }

    pub(super) fn mobile_air_allowed(&self,id:u64,target:u64,now:u64)->bool{
        self.mobile_air_work.allowed(id,target,now)
    }

    pub(super) fn air_attempt_stalled(&self,id:u64,target:u64)->bool{
        self.air_flights.get(&id).is_some_and(|f|f.target==Some(target)&&f.failed)
    }

    pub(super) fn air_type_purchase_due(&self,ty:crate::sim::intern::InternedId,now:u64)->bool{
        self.air_idle_types.get(&ty).is_none_or(|at|now.saturating_sub(*at)<450)
    }

    fn air_failure(&mut self,ty:crate::sim::intern::InternedId,target:u64,cell:Cell,now:u64){
        self.air_failed.insert((ty,target),(cell,now));
    }

    pub(super) fn urgent_order(&self,id:u64,goal:Goal,now:u64)->bool{
        self.requested.get(&id).is_some_and(|(g,at)|*g==goal&&*at==now)
    }

    pub(super) fn specialist_returning(&self,actor:u64)->bool{
        self.abandoned.contains(&actor)||self.return_jobs.contains_key(&actor)
    }

    fn remember_leg(&mut self,spy:bool,cell:Cell,reach:i32,now:u64){
        let r=self.failed_legs.entry((spy,cell)).or_insert(RouteFailure{
            reach,at:now,clear_since:None});
        r.reach=r.reach.max(reach);
        r.at=now;r.clear_since=None;
    }

    /// The same route must not be chosen by a fresh engineer merely because
    /// its ID is new. Starting inside permits an outward escape, never re-entry.
    /// Only a new assignment consumes this gate. A confirmed retreat can
    /// leave a remembered danger even if its first leg remains inside it.
    pub(super) fn engineer_assignment(&self,rules:&RuleSet,obs:&Observation<'_>,
        unit:&Unit,target:u64)->bool{
        unit.controllable()&&!unit.in_service()&&!self.reserved(rules,obs,unit)
            &&!self.specialist_returning(unit.entity_id)
            &&obs.observed_object_cell(target).is_some_and(|p|self.specialist_route(false,unit.cell,p)
                &&self.known_control_leg(rules,obs,unit.entity_id,unit.cell,p,false))
            &&obs.can_take_building(rules,unit.entity_id,target)
            &&specialist_approach_safe(rules,obs,unit.entity_id,target)
    }

    pub(super) fn specialist_route(&self,spy:bool,from:Cell,to:Cell)->bool{
        self.failed_legs.iter().filter(|((role,_),_)|*role==spy)
            .all(|((_,cell),failure)|!tactics::path_enters_control_box(
                from,to,*cell,failure.reach)
                ||(distance(*cell,from)<=failure.reach
                    &&safe_leg(&[Envelope{at:*cell,reach:failure.reach}],from,to,true)))
    }

    pub(super) fn route_observation(&self,obs:&Observation<'_>)->Option<Cell>{
        self.failed_legs.iter().filter(|((_,cell),_)|!obs.is_cell_visible(cell.0,cell.1))
            .max_by_key(|(_,f)|f.at).map(|((_,cell),_)|*cell)
    }

    pub(super) fn remember_veto(&mut self,spy:bool,from:Cell,to:Cell,guns:&[Envelope],now:u64){
        // Memorize the actual observed obstruction instead of blacklisting
        // every building that happens to lie beyond it.
        if let Some(g)=guns.iter().filter(|g|
            tactics::path_enters_control_box(from,to,g.at,g.reach))
            .min_by_key(|g|(distance(from,g.at),g.at)){
            self.remember_leg(spy,g.at,g.reach,now);
        }
        // No actual intersecting observed envelope is not evidence that
        // the destination itself is dangerous.
        log::debug!("auto play: stable_u20_route_veto tick={now} spy={spy} from={from:?} to={to:?}");
    }

    pub(super) fn mark_detour(&mut self, actor: u64, tick: u64) {
        self.caution_until.insert(actor,tick.saturating_add(CAUTION_FRAMES));
    }

    pub(super) fn forget(&mut self, actor: u64) {
        self.air_flights.remove(&actor);
        self.wounded.remove(&actor);
        self.caution_until.remove(&actor);
        self.plans.remove(&actor);
        self.requested.remove(&actor);
        self.repair_visits.remove(&actor);
        self.repair_retry_after.remove(&actor);
        self.rear_posts.remove(&actor);
        self.field_progress.remove(&actor);
        self.field_retry_after.remove(&actor);
        self.orphan_progress.remove(&actor);
        self.return_jobs.remove(&actor);
        self.return_retry_after.remove(&actor);
        self.abandoned.remove(&actor);
        self.blocked_at.remove(&actor);
        self.escape_lease.remove(&actor);
        self.escape_failed.remove(&actor);
        self.strike_lease.remove(&actor);
        self.strike_failed.remove(&actor);
    }

    /// Escape is owned by the existing safety director. Retain a previously
    /// accepted *leg* only while its current geometry is still safe. A new
    /// visible threat immediately invalidates it; a trapped unit gets a
    /// bounded replan, not another thousand alternating targets.
    fn escape_post(&mut self,rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
        guns:&[Envelope],rear:Cell,short:bool)->Option<Cell> {
        let now=obs.tick();
        let id=unit.entity_id;
        let agent=obs.entity_type(rules,id).is_some_and(|ty|ty.agent);
        let leg=|post:Cell| {
            let safe=if agent {orders::spy_leg_safe(guns,unit.cell,post,true)}
                else {safe_leg(guns,unit.cell,post,true)};
            post!=unit.cell && valid_cell(rules,obs,unit,post)
                && (safe||escape_reduces(guns,unit.cell,post))
        };
        if let Some(lease)=self.escape_lease.get_mut(&id) {
            let remaining=distance(unit.cell,lease.post);
            if remaining<lease.best {
                lease.best=remaining;
                lease.last_progress=now;
            }
            if remaining>2 && leg(lease.post)
                && now.saturating_sub(lease.last_progress)<450 {
                self.escape_reused=self.escape_reused.saturating_add(1);
                return Some(lease.post);
            }
            if remaining>2 && leg(lease.post) {
                self.escape_failed.insert(id,(lease.post,now.saturating_add(1200)));
                self.escape_stalled=self.escape_stalled.saturating_add(1);
            }
        }
        self.escape_lease.remove(&id);
        let banned=self.escape_failed.get(&id).copied()
            .filter(|(_,until)|now<*until).map(|(post,_)|post);
        let next=retreat_step_except(rules,obs,unit,guns,rear,short,banned)
            .or_else(||front_escape_step_except(rules,obs,unit,guns,rear,short,banned));
        if let Some(post)=next {
            self.escape_lease.insert(id,EscapeLease{
                post,best:distance(unit.cell,post),last_progress:now});
        }
        next
    }
}

/// Refresh a short actor lease on every review. The previous review's lease
/// survives regrouping, so promoting a raider does not erase its caution.
pub(super) fn remember_roles(brain: &mut AssistBrain, tick: u64) {
    let live: BTreeSet<_> = brain.census.units.iter()
        .filter(|u| !u.hand && !u.traits.spawned && matches!(u.slot, Slot::Infantry | Slot::Vehicle))
        .map(|u| u.entity_id).collect();
    // Injury recovery and caution remain ground-only. Request cooldowns
    // and veto diagnostics are shared with review_air_strikes. A fixed-wing
    // actor must retain those records while alive, even during native
    // reload/return when it may temporarily be unorderable.
    let aircraft: BTreeSet<_> = brain.census.units.iter()
        .filter(|u| !u.hand && !u.traits.spawned && u.slot == Slot::Aircraft)
        .map(|u| u.entity_id).collect();
    brain.safety.wounded.retain(|id| live.contains(id));
    brain.safety.requested.retain(|id, _| live.contains(id) || aircraft.contains(id));
    brain.safety.blocked_at.retain(|id, _| live.contains(id) || aircraft.contains(id));
    let ships:BTreeSet<_>=brain.census.units.iter()
        .filter(|u|!u.hand&&!u.traits.spawned&&u.slot==Slot::Ship)
        .map(|u|u.entity_id).collect();
    brain.safety.escape_lease.retain(|id,_|live.contains(id)||ships.contains(id));
    brain.safety.escape_failed.retain(|id,(_,until)|
        (live.contains(id)||ships.contains(id))&&tick<*until);
    brain.safety.strike_lease.retain(|id,_|live.contains(id));
    brain.safety.strike_failed.retain(|id,(_,until)|live.contains(id)&&tick<*until);
    brain.safety.caution_until.retain(|id, until| live.contains(id) && tick < *until);
    let raiders = brain.squads.all().iter()
        .filter(|s| matches!(s.role, Role::Harass | Role::Scout))
        .flat_map(|s| s.members.iter().copied());
    for actor in raiders.chain(brain.census.units.iter().filter(|u|
        u.traits.scout || brain.avoid_retreat_until.get(&u.entity_id).is_some_and(|end| tick < *end)
            || brain.crate_claims.contains_key(&u.entity_id)
            || brain.crate_returns.contains_key(&u.entity_id))
        .map(|u| u.entity_id)) {
        if live.contains(&actor) {
            brain.safety.caution_until.insert(actor, tick.saturating_add(CAUTION_FRAMES));
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Envelope { pub(super) at: Cell, pub(super) reach: i32 }

#[derive(Clone, Copy, Debug)]
struct FixedControl {
    gun:Envelope,
    foundation:Cell,
    last_seen:u64,
    needs_sensor:bool,
}

/// A time horizon is not evidence that a fixed structure vanished. All cells
/// in the last observed footprint must be surveyed before absence can retire
/// a contact. Potentially cloaked types require sensor coverage too.
fn observed_footprint(at:Cell,foundation:Cell,visible:impl Fn(Cell)->bool)->bool {
    (0..foundation.1.max(1)).all(|dy|(0..foundation.0.max(1)).all(|dx|
        at.0.checked_add(dx).zip(at.1.checked_add(dy)).is_some_and(&visible)))
}

impl FixedControl {
    fn retain_contact(&self,owned:bool,seen:bool,surveyed:impl Fn(Cell)->bool)->bool {
        !owned&&(seen||!observed_footprint(self.gun.at,self.foundation,surveyed))
    }
}

pub(super) fn envelopes(rules: &RuleSet, obs: &Observation<'_>, actor: u64,
    visible: &[EnemyEntity], all_weapons: bool) -> Vec<Envelope> {
    let Some(victim) = obs.entity_type(rules, actor) else { return Vec::new(); };
    let immune=!victim.agent&&tactics::psychic_immune(rules,obs,actor);
    visible.iter().filter_map(|enemy| {
        let ty = obs.object_type(rules, enemy.type_id)?;
        // Spies must use the same actor-specific disguise policy here
        // as at capture/recon admission. Ordinary tanks and engineers
        // keep the original danger model unchanged.
        if victim.agent {
            let reach=orders::spy_threat_reach(rules,obs,actor,enemy.entity_id);
            return (reach>0).then_some(Envelope{at:enemy.cell,reach});
        }
        let control = if immune {
            0
        } else { tactics::actor_control_reach(rules,obs,enemy.entity_id).unwrap_or(0) };
        if !all_weapons && ty.category != ObjectCategory::Building && control <= 0 {
            return None;
        }
        if ty.category == ObjectCategory::Building
            && !obs.visible_enemy_building_operational(rules, enemy.entity_id) { return None; }
        let reach = tactics::danger_reach_against(rules,obs,enemy.entity_id,actor)
            .max(control);
        // Preserve the avoidance pass's one-cell-outside corners for healthy
        // raiders. Fragile specialists/casualties use an extra cell.
        let margin=if all_weapons && victim.engineer && ty.category!=ObjectCategory::Building {3}
            else if all_weapons {1} else {0};
        (reach > 0).then_some(Envelope { at: enemy.cell, reach: reach.saturating_add(margin) })
    }).collect()
}

fn covered(guns: &[Envelope], cell: Cell) -> bool {
    guns.iter().any(|g| distance(g.at, cell) <= g.reach)
}

/// A segment may leave a box it already starts in, but it must move outward
/// along a dominant axis. It must not cross its center or enter a second box.
pub(super) fn safe_leg(guns: &[Envelope], from: Cell, to: Cell, escape: bool) -> bool {
    guns.iter().all(|g| {
        if !tactics::path_enters_control_box(from, to, g.at, g.reach) { return true; }
        let x = i64::from(from.0) - i64::from(g.at.0);
        let y = i64::from(from.1) - i64::from(g.at.1);
        let dx = i64::from(to.0) - i64::from(from.0);
        let dy = i64::from(to.1) - i64::from(from.1);
        let outward = (x == 0 && y == 0 && (dx != 0 || dy != 0))
            || (x.abs() >= y.abs() && x * dx > 0)
            || (y.abs() >= x.abs() && y * dy > 0);
        escape && distance(g.at, from) <= g.reach && outward
            && distance(g.at, to) > distance(g.at, from)
    })
}

/// Finite segment against a circular cell-space estimate. Ordinary mobile
/// weapons do not cover every corner of their square bounding box.
/// Use integer arithmetic and clamp the closest point to the segment.
/// This is not a native route planner or an exact prediction of moving fire.
pub(super) fn crosses_mobile_range(from:Cell,to:Cell,at:Cell,reach:i32)->bool {
    let dx=i128::from(to.0)-i128::from(from.0);
    let dy=i128::from(to.1)-i128::from(from.1);
    let ax=i128::from(at.0)-i128::from(from.0);
    let ay=i128::from(at.1)-i128::from(from.1);
    let len=dx*dx+dy*dy;
    let r=i128::from(reach.max(0));
    let dot=ax*dx+ay*dy;
    if len==0 || dot<=0 { return ax*ax+ay*ay<=r*r; }
    if dot>=len { return (ax-dx)*(ax-dx)+(ay-dy)*(ay-dy)<=r*r; }
    let cross=ax*dy-ay*dx;
    cross*cross<=r*r*len
}

/// One approach policy for new and continuing engineering/garrison entry.
/// Fixed batteries and psychic effects retain their hard envelope. Mobile
/// ordinary guns use their actual effective weapon reach plus one cell, not
/// a three-cell speculative engineer margin and a square across the map.
/// Native present return fire is also a veto. No unseen actors are queried.
pub(super) struct CaptureRisk {
    hard:Vec<Envelope>,
    mobile:Vec<Envelope>,
    present_fire:bool,
}
impl CaptureRisk {
    pub(super) fn read(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
        from:Cell,visible:&[EnemyEntity])->Self {
        let mut risk=Self{hard:Vec::new(),mobile:Vec::new(),present_fire:false};
        if obs.entity_type(rules,actor).is_none(){
            risk.present_fire=true;
            return risk;
        }
        let immune=tactics::psychic_immune(rules,obs,actor);
        for enemy in visible {
            let Some(ty)=obs.object_type(rules,enemy.type_id) else{continue;};
            let fixed=ty.category==ObjectCategory::Building;
            if fixed && !obs.visible_enemy_building_operational(rules,enemy.entity_id) {
                continue;
            }
            let control=if immune {0}else{
                tactics::actor_control_reach(rules,obs,enemy.entity_id).unwrap_or(0)
            };
            if control>0 {risk.hard.push(Envelope{at:enemy.cell,reach:control+1});}
            let reach=tactics::effective_reach_against(rules,obs,enemy.entity_id,actor);
            if reach<=0 {continue;}
            let (w,h)=ty.foundation.dimensions();
            let footprint=if fixed {i32::from(w.max(h)).max(1)}else{1};
            if distance(from,enemy.cell)<=reach.saturating_add(footprint).saturating_add(2)
                && obs.engage(rules,enemy.entity_id,actor)==Engage::Ready {
                risk.present_fire=true;
            }
            let gun=Envelope{at:enemy.cell,reach:reach+1};
            if fixed {risk.hard.push(gun);}else{risk.mobile.push(gun);}
        }
        risk
    }
    pub(super) fn route(&self,from:Cell,to:Cell)->bool {
        !self.present_fire && safe_leg(&self.hard,from,to,false)
            && self.mobile.iter().all(|g|!crosses_mobile_range(from,to,g.at,g.reach))
    }
    /// Native Capture and its preflight use the same geometry. A real detour
    /// through either a fixed box or mobile gun still fails this check.
    fn route_prefix(&self,from:Cell,route:&[Cell])->bool {
        let mut last=from;
        route.iter().all(|&next| {
            let clear=next==last||self.route(last,next);
            last=next;
            clear
        })
    }
}

pub(super) fn capture_leg_safe(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    from:Cell,to:Cell,visible:&[EnemyEntity])->bool {
    CaptureRisk::read(rules,obs,actor,from,visible).route(from,to)
}

/// Native Capture stores the object in BOTH attack and navigation state.
/// Capture's native update can restore navigation from the target after a
/// momentary loss of NavCom. A cancelled L4 job is not a cancelled click.
/// Only own, controllable actors' existing target IDs are read here; callers
/// still have to observe the site before issuing a NEW capture.
pub(super) fn native_capture_target(obs:&Observation<'_>,unit:&Unit)->Option<u64> {
    if !unit.controllable() || unit.mission.known()!=Some(MissionType::Capture) {
        return None;
    }
    obs.own_destination_object(unit.entity_id)
        .or_else(||obs.attack_target(unit.entity_id))
}

fn capture_approach(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64,
    engineer:bool,visible:&[EnemyEntity],remembered:Option<Cell>,risk:Option<&CaptureRisk>)->bool {
    let Some(from)=obs.observed_object_cell(actor) else{return false;};
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    let route_ok=|to|risk.map_or_else(||capture_leg_safe(rules,obs,actor,from,to,visible),
        |known|known.route(from,to));
    let Some(to)=obs.observed_object_cell(target) else {
        // A continuing native click may pass out of current sight. The
        // remembered coordinate is not a new click or a hidden entity query.
        // A visible empty/invalid site cannot use this exception.
        return remembered.is_some_and(|to|!obs.is_cell_visible(to.0,to.1)&&route_ok(to));
    };
    if engineer {
        let reachable=orders::building_perimeter_reachable(
            rules,obs,ty.movement_zone,from,target);
        if !reachable || !super::site_risk::capture_direct_safe(rules,obs,target,to,visible) {
            return false;
        }
    } else if !obs.can_garrison(rules,actor,target) {
        return false;
    }
    route_ok(to)
}

pub(super) fn specialist_approach_safe(rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,target:u64)->bool {
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    capture_approach(rules,obs,actor,target,true,&visible,None,None)
}

pub(super) fn garrison_approach_safe(rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,target:u64)->bool {
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    capture_approach(rules,obs,actor,target,false,&visible,None,None)
}

/// Preserve observations of damaged/lost specialists across actor cleanup.
/// Disappearance is not a death or success receipt: only remember a
/// *possible* failed approach if the unit was still away from its target.
pub(super) fn observe_specialist_routes(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    if now%15!=0{return;}
    if !obs.forces_enabled(){
        brain.safety.specialist_samples.clear();return;
    }
    let mut current=BTreeMap::new();
    let visible=std::cell::OnceCell::<Vec<EnemyEntity>>::new();
    for u in brain.census.units.iter().filter(|u|
        u.controllable()&&(u.traits.engineer||u.traits.spy)
            &&(!u.in_service()||u.mission.known()==Some(MissionType::Capture))){
        let id=u.entity_id;
        if brain.safety.specialist_returning(id){continue;}
        let target=native_capture_target(obs,u);
        let destination=target.and_then(|t|obs.observed_object_cell(t))
            .or_else(||obs.destination(id));
        let Some(destination)=destination else{continue;};
        let known=visible.get_or_init(||obs.visible_enemy_entities().collect());
        let exposed=if u.traits.spy{
            !orders::spy_leg_safe(&envelopes(rules,obs,id,known,true),u.cell,u.cell,false)
        }else{
            !CaptureRisk::read(rules,obs,id,u.cell,known).route(u.cell,u.cell)
        };
        let sample=SpecialistSample{spy:u.traits.spy,cell:u.cell,
            hp:u.health_permille,destination,target,exposed};
        if let Some(old)=brain.safety.specialist_samples.get(&id).copied(){
            if sample.hp<old.hp&&distance(sample.cell,destination)>2{
                // Actual observed HP loss is independent evidence even
                // when the responsible attacker cannot be identified.
                brain.safety.remember_leg(sample.spy,sample.cell,3,now);
                if sample.hp.saturating_add(100)<old.hp {
                    brain.tracked.cancel_for_safety(id);
                    brain.safety.abandon(id);
                }
                log::debug!("auto play: stable_u20_specialist_damage tick={now} actor={id} cell={:?}",sample.cell);
            }
        }
        current.insert(id,sample);
    }
    for (id,old) in std::mem::take(&mut brain.safety.specialist_samples){
        if old.exposed&&!current.contains_key(&id)&&!obs.owns_object(id)
            &&!old.target.is_some_and(|target|obs.owns_object(target))
            &&distance(old.cell,old.destination)>3{
            brain.safety.remember_leg(old.spy,old.cell,3,now);
            log::info!("auto play: stable_u20_specialist_missing tick={now} actor={id} cell={:?} target={:?} outcome=unconfirmed",old.cell,old.target);
        }
    }
    brain.safety.specialist_samples=current;
    if brain.safety.failed_legs.is_empty()||now%30!=0{return;}
    // Clear a memory only from a fresh observation of the danger region.
    // Use a conservative rule-based threat bound (not a hidden ID lookup).
    let threats:Vec<_>=obs.visible_enemy_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if ty.category==ObjectCategory::Building
            &&!obs.visible_enemy_building_operational(rules,e.entity_id){return None;}
        let reach=tactics::actor_reach(rules,obs,e.entity_id)
            .max(tactics::actor_control_reach(rules,obs,e.entity_id).unwrap_or(0));
        (reach>0).then_some((e.cell,reach.saturating_add(2)))
    }).collect();
    brain.safety.failed_legs.retain(|(_,cell),f|{
        let observed=obs.is_cell_visible(cell.0,cell.1);
        let threatened=threats.iter().any(|(at,reach)|
            distance(*at,*cell)<=reach.saturating_add(f.reach));
        if !observed||threatened{f.clear_since=None;return true;}
        let since=*f.clear_since.get_or_insert(now);
        now.saturating_sub(since)<180||now.saturating_sub(f.at)<300
    });
}

fn ground_actor(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit) -> bool {
    matches!(unit.slot, Slot::Infantry | Slot::Vehicle)
        && obs.object_type(rules, unit.type_id).is_some_and(|ty|
            ty.movement_zone != MovementZone::Fly && !ty.balloon_hover && !ty.jumpjet)
}

pub(super) fn ground_recovery_unit(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit) -> bool {
    ground_actor(rules, obs, unit) && unit.traits.combat
        && doctrine::actor_duty(rules,obs,unit.entity_id).is_some_and(|duty| !matches!(
            duty, doctrine::Duty::Disposable | doctrine::Duty::BombPlanter))
}

fn recovery_floor(hero: bool) -> u16 { if hero { 850 } else { 600 } }
fn entry_floor(hero: bool) -> u16 { if hero { 750 } else { 300 } }

fn ranked_entry_floor(hero:bool,elite:bool)->u16 {
    if hero {entry_floor(true)}else if elite {550}else{entry_floor(false)}
}
fn ranked_recovery_floor(hero:bool,elite:bool)->u16 {
    if hero {recovery_floor(true)}else if elite {700}else{recovery_floor(false)}
}

fn in_rear(brain:&AssistBrain,cell:Cell)->bool {
    brain.census.base_cell.is_some_and(|home|distance(home,cell)<=16)
        || brain.census.refinery_cells.iter().any(|home|distance(*home,cell)<=12)
}

fn voluntary_repair_due(unit:&Unit,rear:bool)->bool {
    unit.slot==Slot::Vehicle && unit.health_permille<=(if rear {850}else{650})
        && !unit.traits.harvester && !unit.traits.yard_maker
}

fn available_field_healer(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    unit:&Unit,visible:&[EnemyEntity])->bool {
    // Only an observed nearby compatible healer in a safe work area.
    brain.census.units.iter().any(|medic|medic.controllable() && !medic.in_service()
        && medic.health_permille>=600 && distance(medic.cell,unit.cell)<=24
        && super::advanced::field_healer(rules,obs,medic.entity_id)
        && super::advanced::field_heal_compatible(rules,obs,medic.entity_id,unit.entity_id)
        && orders::reachable(rules,obs,medic.entity_id,unit.cell)
        && safe_leg(&envelopes(rules,obs,medic.entity_id,visible,true),
            medic.cell,unit.cell,false))
}

fn casualty_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    guns:&[Envelope],now:u64)->Option<Cell> {
    let id=unit.entity_id;
    let valid=|p:Cell|valid_cell(rules,obs,unit,p) && !covered(guns,p)
        && safe_leg(guns,unit.cell,p,true)
        && brain.census.refinery_cells.iter().all(|at|distance(*at,p)>4)
        && brain.census.repair_sites.iter().all(|(at,_)|distance(*at,p)>4);
    if let Some((post,since))=brain.safety.rear_posts.get(&id).copied() {
        // Do not make a safe patient orbit the base on every sample.
        let crowded=brain.census.units.iter().filter(|u|u.entity_id!=id
            && matches!(u.slot,Slot::Infantry|Slot::Vehicle)
            && distance(u.cell,post)<=1).take(3).count()>=3;
        if valid(post) && (!crowded || now.saturating_sub(since)<180) {return Some(post);}
    }
    let mut best=None;
    for anchor in brain.census.yard_cells.iter().copied()
        .chain(brain.census.refinery_cells.iter().copied()).chain(brain.census.base_cell) {
        for r in [5i32,8,11,14] {
            for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r),
                (r,r/2),(-r,r/2),(r,-r/2),(-r,-r/2)] {
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(anchor.0)+dx),
                    u16::try_from(i32::from(anchor.1)+dy)) else{continue;};
                let post=(x,y);
                if !valid(post){continue;}
                let crowded=brain.census.units.iter().filter(|u|u.entity_id!=id
                    && distance(u.cell,post)<=2).count();
                let reserved=brain.safety.rear_posts.iter().filter(|(other,(p,_))|
                    **other!=id && distance(*p,post)<=3).count();
                let score=(crowded+reserved*4,distance(unit.cell,post),r,post);
                if best.is_none_or(|old|score<old){best=Some(score);}
            }
        }
    }
    best.map(|(_,_,_,p)|p)
}

/// Actual repair visit, not merely a depot in the global census. Each
/// building is reserved once; unsafe or unreachable bays do not qualify.
fn repair_depot(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    guns:&[Envelope],claims:&BTreeMap<u64,u64>)->Option<u64> {
    if unit.slot!=Slot::Vehicle || obs.credits()<=0 {return None;}
    let id=unit.entity_id;
    let ty=obs.object_type(rules,unit.type_id)?;
    brain.census.repair_sites.iter().filter(|(cell,bay)|
        obs.can_visit_own_repair_bay(rules,id,*bay)
        && claims.get(bay).is_none_or(|actor|*actor==id)
        && orders::building_perimeter_reachable(rules,obs,ty.movement_zone,unit.cell,*bay)
        && safe_leg(guns,unit.cell,*cell,true) && !covered(guns,*cell))
        .min_by_key(|(cell,bay)|(brain.safety.repair_visits.get(&id)
            .is_none_or(|(old,_,_)|old!=bay),distance(*cell,unit.cell),*bay)).map(|(_,bay)|*bay)
}

fn valid_cell(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit, cell: Cell) -> bool {
    obs.is_cell_in_playfield(cell.0, cell.1)
        && (!obs.has_ground_grid() || obs.is_ground_walkable(cell.0, cell.1))
        && orders::reachable(rules, obs, unit.entity_id, cell)
}

fn within_firing_annulus(cell: Cell, at: Cell, inner: i32, outer: i32) -> bool {
    let dx = i64::from(cell.0)-i64::from(at.0);
    let dy = i64::from(cell.1)-i64::from(at.1);
    let d2 = dx*dx+dy*dy;
    outer >= inner && d2 >= i64::from(inner)*i64::from(inner)
        && d2 <= i64::from(outer)*i64::from(outer)
}

/// A conservative firing annulus for a concrete visible building. Use the
/// actual legal damaging weapon and its min/max range (not a guessed type
/// name), a one-cell margin at maximum reach, and all visible fixed/control
/// envelopes. This is a geometric admission, not a native path proof.
pub(super) fn firing_post(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    target: u64, at: Cell, search: bool) -> Option<Cell> {
    if !ground_actor(rules,obs,unit) || !obs.can_hurt(rules,unit.entity_id,target) { return None; }
    let ty = obs.entity_type(rules,unit.entity_id)?;
    let victim = obs.entity_type(rules,target)?;
    if victim.category!=ObjectCategory::Building || obs.is_deployed(unit.entity_id) {return None;}
    use crate::rules::combat_capability::{WeaponMatch,weapon_match};
    let per_cell=crate::util::lepton::LEPTONS_PER_CELL_I32;
    let count=if ty.gunner {1}else{ty.weapon_record_count()};
    let weapon=(0..count).filter_map(|slot|obs.observed_actor_weapon(rules,unit.entity_id,slot))
        .filter(|w|matches!(weapon_match(rules,w,victim,false),WeaponMatch::Direct(_))
            || (w.spawner && !w.never_use && !w.suicide
                && w.minimum_range_leptons<w.range_leptons
                && rules.weapon_projectile(w).is_some_and(|p|p.ag)
                && super::siege_counter::effective_ground_warhead(rules,ty,w,victim)))
        .max_by_key(|w|w.range_leptons)?;
    let outer = (weapon.range_leptons.div_euclid(per_cell)-1).clamp(0,32);
    let inner = weapon.minimum_range_leptons.max(0).div_euclid(per_cell)+1;
    if outer < inner { return None; }
    let visible: Vec<_> = obs.visible_enemy_entities().collect();
    let guns = envelopes(rules,obs,unit.entity_id,&visible,false);
    let valid = |cell: Cell| {
        within_firing_annulus(cell,at,inner,outer)
            && !covered(&guns,cell)
            && safe_leg(&guns,unit.cell,cell,true)
            && valid_cell(rules,obs,unit,cell)
    };
    // A live destination is a lease, not a reason to keep resetting Move.
    if let Some(cell) = obs.destination(unit.entity_id).filter(|cell| valid(*cell)) { return Some(cell); }
    if !search { return None; }
    let mut best = None;
    // Sample a fixed number of points on the outside four rings. Include
    // axial and diagonal-offset points so one blocked lane isn't fatal.
    for r in (inner.max(outer-3)..=outer).rev() {
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),
            (r*3/4,r/2),(r*3/4,-r/2),(-r*3/4,r/2),(-r*3/4,-r/2),
            (r/2,r*3/4),(-r/2,r*3/4),(r/2,-r*3/4),(-r/2,-r*3/4)] {
            let (Ok(x),Ok(y)) = (u16::try_from(i32::from(at.0)+dx),
                u16::try_from(i32::from(at.1)+dy)) else { continue; };
            let cell = (x,y);
            if cell == unit.cell || !valid(cell) { continue; }
            let score = (distance(unit.cell,cell),std::cmp::Reverse(distance(cell,at)),cell);
            if best.is_none_or(|old| score < old) { best=Some(score); }
        }
    }
    best.map(|(_,_,cell)| cell)
}

/// A native in-range attack does not need to chase. Reject positions inside
/// another currently observed fixed weapon or psychic-control envelope.
pub(super) fn firing_here(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit, target: u64) -> bool {
    if obs.engage(rules,unit.entity_id,target) != Engage::Ready
        || !obs.can_hurt(rules,unit.entity_id,target) { return false; }
    let visible: Vec<_> = obs.visible_enemy_entities().collect();
    !covered(&envelopes(rules,obs,unit.entity_id,&visible,false),unit.cell)
}

fn safety_request_due(last:Option<&(Goal,u64)>,goal:Goal,now:u64)->bool{
    let retry=if matches!(goal,Goal::Move{..}) {120}else{RETRY_FRAMES};
    last.is_none_or(|(g,at)|*g!=goal||now.saturating_sub(*at)>=retry)
}

fn shooting(rules: &RuleSet, obs: &Observation<'_>, actor: u64) -> bool {
    obs.attack_target(actor).is_some_and(|target| obs.observed_object_cell(target).is_some()
        && obs.is_hostile(target) && obs.engage(rules, actor, target) == Engage::Ready)
}

/// Short outward steps also work while L2 protects a live firing mission
/// against long movement orders. Prefer the rear, never a second gun box.
fn retreat_step(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    guns: &[Envelope], rear: Cell, short: bool) -> Option<Cell> {
    retreat_step_except(rules,obs,unit,guns,rear,short,None)
}

fn retreat_step_except(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    guns: &[Envelope], rear: Cell, short: bool, avoid:Option<Cell>) -> Option<Cell> {
    let max = if short { 2 } else { 8 };
    let agent=obs.entity_type(rules,unit.entity_id).is_some_and(|ty|ty.agent);
    let mut best = None;
    for ring in [2i32, 4, 6, 8] {
        if ring > max { break; }
        for (dx, dy) in [(-ring,0),(ring,0),(0,-ring),(0,ring),
            (-ring,-ring),(-ring,ring),(ring,-ring),(ring,ring)] {
            let (Ok(x), Ok(y)) = (u16::try_from(i32::from(unit.cell.0)+dx),
                u16::try_from(i32::from(unit.cell.1)+dy)) else { continue; };
            let cell = (x,y);
            if avoid==Some(cell) {continue;}
            let safe=if agent {orders::spy_leg_safe(guns,unit.cell,cell,true)}
                else{safe_leg(guns,unit.cell,cell,true)};
            if !safe || !valid_cell(rules, obs, unit, cell) { continue; }
            let inside=if agent {!orders::spy_leg_safe(guns,cell,cell,false)}
                else{covered(guns,cell)};
            let score = (inside, distance(cell,rear), ring, cell);
            if best.is_none_or(|old| score < old) { best = Some(score); }
        }
    }
    best.map(|(_,_,_,cell)| cell)
}

/// Secondary escape for overlapping batteries: leaving every envelope in
/// one step can be geometrically impossible. Never enter a new envelope, and
/// require the exposure count/depth to decrease strictly. Only front review
/// uses this fallback; specialists and wounded-service routes remain strict.
fn exposure(guns:&[Envelope],cell:Cell)->(usize,i64) {
    guns.iter().fold((0,0),|(count,depth),gun| {
        let d=distance(gun.at,cell);
        if d<=gun.reach {(count+1,depth+i64::from(gun.reach-d+1))} else {(count,depth)}
    })
}
fn escape_reduces(guns:&[Envelope],from:Cell,to:Cell)->bool {
    exposure(guns,to)<exposure(guns,from)
        && guns.iter().all(|gun|distance(gun.at,from)<=gun.reach
            || !tactics::path_enters_control_box(from,to,gun.at,gun.reach))
}
fn front_escape_step(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,guns:&[Envelope],rear:Cell,short:bool)->Option<Cell> {
    front_escape_step_except(rules,obs,unit,guns,rear,short,None)
}

fn front_escape_step_except(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    guns:&[Envelope],rear:Cell,short:bool,avoid:Option<Cell>)->Option<Cell> {
    let mut best=None;
    for ring in [2i32,4,6,8] {
        if short && ring>2 {break;}
        for (dx,dy) in [(-ring,0),(ring,0),(0,-ring),(0,ring),(-ring,-ring),(-ring,ring),(ring,-ring),(ring,ring)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(unit.cell.0)+dx),u16::try_from(i32::from(unit.cell.1)+dy)) else {continue;};
            let cell=(x,y);
            if avoid==Some(cell) {continue;}
            if !escape_reduces(guns,unit.cell,cell)||!valid_cell(rules,obs,unit,cell) {continue;}
            let score=(exposure(guns,cell),distance(cell,rear),ring,cell);
            if best.is_none_or(|old|score<old) {best=Some(score);}
        }
    }
    best.map(|(_,_,_,cell)|cell)
}

pub(super) fn local_reset_post(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    visible:&[EnemyEntity],rear:Cell)->Option<Cell> {
    let guns=envelopes(rules,obs,unit.entity_id,visible,true);
    retreat_step(rules,obs,unit,&guns,rear,false)
        .or_else(||front_escape_step(rules,obs,unit,&guns,rear,false))
}

/// Preserve a native withdrawal only while it still reduces the actual
/// observed exposure and remains reachable.
pub(super) fn withdrawal_leg_safe(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    post:Cell,visible:&[EnemyEntity])->bool{
    let guns=envelopes(rules,obs,unit.entity_id,visible,true);
    post!=unit.cell&&valid_cell(rules,obs,unit,post)
        &&(safe_leg(&guns,unit.cell,post,true)||escape_reduces(&guns,unit.cell,post))
}

pub(super) fn safe_attack_leg(rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,
    cell:Cell,visible:&[EnemyEntity])->bool {
    safe_leg(&envelopes(rules,obs,unit.entity_id,visible,true),unit.cell,cell,false)
}

fn native_goal(obs: &Observation<'_>, unit: &Unit) -> Option<Goal> {
    let id = unit.entity_id;
    match unit.mission.known() {
        Some(MissionType::Capture) => native_capture_target(obs,unit).map(|target|Goal::Capture{target}),
        Some(MissionType::Enter) => obs.own_destination_object(id).map(|target| Goal::Enter {target}),
        Some(MissionType::Attack) => obs.attack_target(id).map(|target| Goal::Attack {target})
            .or_else(|| obs.destination(id).map(|cell| Goal::AttackMove {cell})),
        Some(MissionType::AttackMove) => obs.destination(id)
            .map(|cell| Goal::AttackMove {cell})
            .or_else(|| obs.attack_target(id).map(|target| Goal::Attack {target})),
        Some(MissionType::Move) => obs.destination(id)
            .map(|cell| Goal::Move {cell})
            .or_else(|| obs.own_destination_object(id).map(|target| Goal::MoveToObject {target}))
            .or_else(|| obs.attack_target(id).map(|target| Goal::Attack {target})),
        _ => obs.attack_target(id).map(|target| Goal::Attack {target}),
    }
}

/// Idle native actors have nothing to cancel. If no legal escape post exists,
/// repeatedly issuing Stop cannot improve their safety; it only restarts
/// safety holds and steals the next planner's chance to give a useful order.
/// An actual Attack, Capture or moving destination must still be reviewed.
fn idle_without_native_action(native:Option<Goal>,destination:Option<Cell>,at:Cell)->bool {
    native.is_none() && destination.is_none_or(|p|p==at)
}

fn futile_idle_stop(native:Option<Goal>,destination:Option<Cell>,at:Cell,
    escape:Option<Cell>)->bool {
    escape.is_none() && idle_without_native_action(native,destination,at)
}

/// A safety gate must not reuse a Counter kill-window after a later gate
/// removed any of its shooters. Rechecking is necessary only on that edge,
/// not every frame of an otherwise ordinary battle.
fn counter_cohort_changed(cohorts:&BTreeMap<u64,BTreeSet<u64>>,
    preempted:&BTreeMap<u64,Option<Goal>>)->bool {
    cohorts.values().any(|actors|actors.iter().any(|id|preempted.contains_key(id)))
}

fn unsafe_goal(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    guns: &[Envelope], goal: Goal) -> bool {
    let id = unit.entity_id;
    let agent=obs.entity_type(rules,id).is_some_and(|ty|ty.agent);
    let clear=|at,escape|if agent {orders::spy_leg_safe(guns,unit.cell,at,escape)}
        else{safe_leg(guns,unit.cell,at,escape)};
    let to = match goal {
        Goal::Stop => return false,
        Goal::Move {cell} => return !clear(cell,true),
        // A wall cell is the *shot*, not the tank's destination. Check the
        // actual firing annulus and current defended post instead of asking
        // the vehicle to walk into its enemy's unwalkable wall tile.
        Goal::AttackCell {cell} if obs.is_cell_visible(cell.0,cell.1)
            && obs.wall_at(rules,cell.0,cell.1) => {
            return !super::capture_access::can_fire_wall_from(rules,obs,id,unit.cell,cell)
                || !clear(unit.cell,false);
        }
        Goal::AttackMove {cell} | Goal::GuardAt {cell} | Goal::AttackCell {cell} => Some(cell),
        Goal::Attack {target} => {
            let Some(cell) = obs.observed_object_cell(target) else { return true; };
            if !obs.is_hostile(target)&&!obs.can_disarm_own_bomb(rules,id,target){return true;}
            // A remote MakeupKit disguise is a native shot, not a walk
            // towards the specimen. Review the actual position instead.
            if obs.entity_type(rules,id).is_some_and(|ty|ty.agent
                && orders::disguise_shot_is_remote(rules,ty))
                && obs.entity_type(rules,target).is_some_and(|ty|
                    ty.category==ObjectCategory::Infantry)
                && obs.can_engage(rules,id,target) {
                return !clear(unit.cell,false);
            }
            // A safe V3/Prism shot need not enter the target's own gun box.
            Some(if obs.engage(rules, id, target) == Engage::Ready { unit.cell } else { cell })
        }
        Goal::Capture {target} => {
            let Some(cell) = obs.observed_object_cell(target) else { return true; };
            if unit.traits.engineer && !obs.can_take_building(rules, id, target) { return true; }
            Some(cell)
        }
        Goal::Enter {target} | Goal::MoveToObject {target} => obs.observed_object_cell(target),
        Goal::Guard | Goal::Scatter | Goal::Deploy => Some(unit.cell),
        _ => return false,
    };
    to.is_none_or(|to| !clear(to,false))
}

fn clear_task(brain: &mut AssistBrain, actor: u64) {
    brain.tracked.cancel_for_safety(actor);
    brain.specialist_waypoints.remove(&actor);
    brain.crate_claims.remove(&actor);
    brain.crate_returns.remove(&actor);
    // Do not discard a carrier's existing ferry ticket just because the
    // carrier is wounded: its passenger may already be aboard. The native
    // cargo and the ferry's existing lease/return logic remain authoritative.
    brain.specialist_shuttles.retain(|_,task|{
        task.cancel_waiting(actor);
        !task.is_empty()
    });
}

/// Re-evaluate injuries before other force orders. Arrival at home, a won
/// exchange or an absent repair bay is never evidence that health recovered.
pub(super) fn recover(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    tick: u64, out: &mut Outbox) {
    brain.safety.plans.clear();
    if !brain.safety.announced {
        log::info!("auto play: safety_continuity tick={tick}");
        brain.safety.announced = true;
    }
    let units: Vec<_> = brain.census.units.iter().filter(|u| !u.hand
        && (brain.safety.wounded.contains(&u.entity_id)
            || brain.safety.repair_visits.contains_key(&u.entity_id)
            || obs.own_repair_service(rules,u.entity_id)
            || u.health_permille <= ranked_entry_floor(u.traits.irreplaceable,obs.own_elite(u.entity_id)).max(650)
            || (u.health_permille<=850 && in_rear(brain,u.cell))
            || (u.traits.combat && obs.has_parasite(u.entity_id)))
        && ground_recovery_unit(rules, obs, u)).copied().collect();
    let live: BTreeSet<_> = units.iter().map(|u| u.entity_id).collect();
    brain.safety.wounded.retain(|id| live.contains(id));
    // Existing native docking visits get first refusal on their bay. Reserve
    // an otherwise empty bay once per frame, not one request per casualty.
    brain.safety.repair_visits.retain(|id,_|live.contains(id));
    brain.safety.rear_posts.retain(|id,_|live.contains(id) && brain.safety.wounded.contains(id));
    brain.safety.field_progress.retain(|id,_|live.contains(id));
    brain.safety.field_retry_after.retain(|id,end|live.contains(id) && tick<*end);
    brain.safety.repair_retry_after.retain(|id,end|live.contains(id) && tick<*end);
    let mut bay_claims = BTreeMap::new();
    for unit in &units {
        if unit.mission.known()==Some(MissionType::Enter)
            && let Some(bay)=obs.own_destination_object(unit.entity_id)
            && obs.own_repair_bay_available(rules,unit.entity_id,bay) {
            bay_claims.entry(bay).or_insert(unit.entity_id);
        }
    }
    for (&id,&(bay,_,progress)) in &brain.safety.repair_visits {
        if obs.own_repair_contact(rules,id,bay)
            || (tick.saturating_sub(progress)<450
                && obs.own_repair_bay_available(rules,id,bay)) {
            bay_claims.entry(bay).or_insert(id);
        }
    }
    let mut visible = None;
    for unit in &units {
        let id = unit.entity_id;
        let parasite = obs.has_parasite(id);
        let already = brain.safety.wounded.contains(&id);
        let servicing = obs.own_repair_service(rules,id)
            || brain.safety.repair_visits.get(&id).is_some_and(|(bay,last,progress)|
                obs.own_repair_contact(rules,id,*bay)
                    && (*last!=unit.cell || tick.saturating_sub(*progress)<450));
        if !already && !parasite && !servicing && unit.health_permille>=600
            && !brain.safety.repair_visits.contains_key(&id)
            && super::advance::decisive_member(brain,tick,id) {continue;}
        let enemies=visible.get_or_insert_with(||obs.visible_enemy_entities().collect::<Vec<_>>());
        if !already && !parasite && !servicing && unit.controllable()
            && !unit.in_service() && !unit.traits.irreplaceable
            && unit.health_permille<=600
            && brain.tracked.tasks.get(id).is_none()
            && !brain.tracked.held(tick,id)
            && !brain.census.factory_handoffs.contains_key(&id)
            && !brain.specialist_shuttles.contains_key(&id)
            && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
        {
            let finish=enemies.iter().filter(|e|
                distance(unit.cell,e.cell)<=16
                    && (obs.attack_target(id)==Some(e.entity_id)
                        || obs.attack_target(e.entity_id)==Some(id))
                    && tactics::finish_window(rules,obs,id,e.entity_id,unit.cell,enemies)
                    && !orders::reclamation_reserved(rules,obs,&brain.census,&brain.tracked,**e))
                .min_by_key(|e|(distance(unit.cell,e.cell),e.entity_id));
            if let Some(e)=finish {
                let goal=Goal::Attack{target:e.entity_id};
                if obs.attack_target(id)==Some(e.entity_id)
                    || orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        id,TrackedKind::Engage,Some(e.entity_id),Some(e.cell),goal)
                {
                    if tick%60==id%60 {
                        log::info!("auto play: stable_u3_finish_window tick={tick} actor={id} target={}",e.entity_id);
                    }
                    continue;
                }
            }
        }
        let guns=envelopes(rules,obs,id,enemies,true);
        let mut depot=repair_depot(brain,rules,obs,unit,&guns,&bay_claims);
        let mut failed_visit=false;
        if let Some((bay,last,progress))=brain.safety.repair_visits.get(&id).copied() {
            let approaching=unit.mission.known()==Some(MissionType::Enter)
                && obs.own_destination_object(id)==Some(bay)
                && obs.own_repair_bay_available(rules,id,bay);
            if servicing {
                depot=Some(bay);
                if last!=unit.cell {brain.safety.repair_visits.insert(id,(bay,unit.cell,tick));}
            } else if approaching && (last!=unit.cell || tick.saturating_sub(progress)<450) {
                // An existing native trip retains its reservation until real
                // movement stalls. Do not ask CanLoad again at its entrance.
                depot=Some(bay);
                if last!=unit.cell {brain.safety.repair_visits.insert(id,(bay,unit.cell,tick));}
            } else if depot!=Some(bay) || (last==unit.cell && tick.saturating_sub(progress)>=450) {
                // Busy/destroyed/blocked depot: stop renewing the failed
                // native trip. Return to a safe rear area instead.
                brain.safety.repair_visits.remove(&id);
                brain.safety.repair_retry_after.insert(id,tick.saturating_add(600));
                log::info!("auto play: stable_u4_repair_abort tick={tick} actor={id} bay={bay} hp={}",unit.health_permille);
                failed_visit=true;
                depot=None;
            } else if last!=unit.cell {
                brain.safety.repair_visits.insert(id,(bay,unit.cell,tick));
            }
        }
        let may_repair=!brain.safety.repair_retry_after.contains_key(&id);
        if !may_repair && !servicing {depot=None;}
        let rearward=in_rear(brain,unit.cell);
        let mut field_heal=rearward && unit.health_permille<950 && !brain.safety.field_retry(id,tick)
            && available_field_healer(brain,rules,obs,unit,enemies);
        if field_heal {
            let sample=brain.safety.field_progress.entry(id).or_insert((unit.health_permille,tick));
            if unit.health_permille>sample.0 {
                *sample=(unit.health_permille,tick);
            }else if tick.saturating_sub(sample.1)>=600 {
                field_heal=false;
                brain.safety.field_progress.remove(&id);
                brain.safety.field_retry_after.insert(id,tick.saturating_add(600));
                log::debug!("auto play: v63_field_treatment_stalled tick={tick} actor={id}");
            }
        }else{brain.safety.field_progress.remove(&id);}
        let repairing=servicing || brain.safety.repair_visits.contains_key(&id)
            || (depot.is_some() && voluntary_repair_due(unit,rearward)) || field_heal;
        let release_floor=if repairing {950}else{
            ranked_recovery_floor(unit.traits.irreplaceable,obs.own_elite(id))};
        if already && unit.health_permille >= release_floor
            && !parasite && !servicing && !failed_visit {
            brain.safety.wounded.remove(&id);
            brain.safety.requested.remove(&id);
            brain.safety.repair_visits.remove(&id);
            brain.safety.rear_posts.remove(&id);
            log::info!("auto play: casualty_recovered tick={tick} actor={id} hp={}", unit.health_permille);
            continue;
        }
        if !already {
            if !unit.controllable() || (unit.in_service() && !servicing)
                || brain.census.factory_handoffs.contains_key(&id)
                || brain.specialist_shuttles.contains_key(&id)
                || brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
                || brain.safety.return_jobs.contains_key(&id) { continue; }
            if !servicing && !(unit.traits.combat && (unit.health_permille <= ranked_entry_floor(unit.traits.irreplaceable,obs.own_elite(id))
                || tactics::exposed_casualty(rules, obs, unit)))
                && !(parasite && depot.is_some())
                && !(voluntary_repair_due(unit,rearward) && may_repair && depot.is_some())
                && !(rearward && unit.health_permille<=850 && field_heal)
                { continue; }
            brain.safety.wounded.insert(id);
            clear_task(brain,id);
            log::info!("auto play: casualty_enter tick={tick} actor={id} hp={}", unit.health_permille);
        }
        brain.tracked.hold(id, tick.saturating_add(1));
        if !unit.controllable() || servicing {
            if servicing && tick%300==id%300 {
                log::info!("auto play: stable_u4_repair_contact tick={tick} actor={id} hp={}",unit.health_permille);
            }
            brain.safety.plans.insert(id,None);
            continue;
        }
        // Do not leave a wounded deployed infantryman on the front merely
        // because its locomotor cannot follow an ordinary Move in that pose.
        if unit.slot == Slot::Infantry && unit.traits.deployer && obs.is_deployed(id) {
            if brain.safety.requested.get(&id).is_none_or(|(g,at)|
                *g != Goal::Deploy || tick.saturating_sub(*at) >= 60) {
                out.command(Command::ToggleInfantryDeploy {entity_id:id});
                brain.safety.requested.insert(id,(Goal::Deploy,tick));
            }
            brain.safety.plans.insert(id,None);
            continue;
        }
        let guns=&guns;
        let rear=if depot.is_none() {
            if let Some(post)=casualty_post(brain,rules,obs,unit,guns,tick) {
                if brain.safety.rear_posts.get(&id).is_none_or(|(old,_)|*old!=post) {
                    brain.safety.rear_posts.insert(id,(post,tick));
                    log::debug!("auto play: v63_rear_post tick={tick} actor={id} post={post:?} heal={field_heal}");
                }
                post
            }else{brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell)}
        }else{
            brain.safety.rear_posts.remove(&id);
            brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell)
        };
        let firing = shooting(rules, obs, id);
        let old = native_goal(obs, unit);
        let unsafe_now = covered(guns,unit.cell);
        let desired = if let Some(target) = depot {
            bay_claims.insert(target,id);
            if !brain.safety.repair_visits.contains_key(&id) {
                brain.safety.repair_visits.insert(id,(target,unit.cell,tick));
                log::info!("auto play: v61_repair_visit tick={tick} actor={id} bay={target} hp={}",unit.health_permille);
            }
            Some(Goal::Enter {target})
        } else if distance(rear,unit.cell)>2 && valid_cell(rules,obs,unit,rear)
            && safe_leg(guns,unit.cell,rear,true) && !covered(guns,rear) && !firing {
            Some(Goal::Move {cell:rear})
        } else if let Some(Goal::Move {cell}) = old.filter(|g| matches!(g,Goal::Move {cell}
            if *cell != unit.cell && safe_leg(guns,unit.cell,*cell,true)
                && (unsafe_now || distance(*cell,rear)<distance(unit.cell,rear)))) {
            Some(Goal::Move {cell})
        } else if unsafe_now || distance(unit.cell,rear)>4 {
            retreat_step(rules,obs,unit,guns,rear,firing)
                .filter(|cell| unsafe_now || distance(*cell,rear)<distance(unit.cell,rear))
                .map(|cell| Goal::Move {cell}).or(Some(Goal::Stop))
        } else if firing && !unsafe_now {
            // Keep a safe in-range shot, not a new pursuit. Native targeting
            // is re-read every frame; if the target leaves range, stop it.
            match old {
                Some(Goal::Attack {..}) => old,
                Some(_) => Some(Goal::Stop),
                None => None,
            }
        } else if old.is_some() || matches!(unit.mission.known(), Some(MissionType::Capture | MissionType::Attack | MissionType::AttackMove | MissionType::Enter)) {
            Some(Goal::Stop)
        } else if unit.traits.combat && !unsafe_now && distance(unit.cell,rear)<=4
            && tick % RETRY_FRAMES == id % RETRY_FRAMES {
            // A casualty without a depot is not useless. A rear-area gun
            // can fire now, without receiving permission to pursue later.
            enemies.iter().filter(|enemy| distance(unit.cell,enemy.cell)<=24
                && obs.engage(rules,id,enemy.entity_id)==Engage::Ready
                && orders::admits(rules,obs,id,&Goal::Attack {target:enemy.entity_id}))
                .min_by_key(|enemy| (distance(unit.cell,enemy.cell),enemy.entity_id))
                .map(|enemy| Goal::Attack {target:enemy.entity_id})
        } else { None };
        let desired = match (desired,old) {
            (Some(Goal::Move {cell}),Some(Goal::AttackMove {cell:old_cell})) if cell == old_cell => Some(Goal::Stop),
            _ => desired,
        };
        let request = desired.filter(|goal| Some(*goal) != old)
            .filter(|goal| brain.safety.requested.get(&id).is_none_or(|(last,at)|
                last != goal || tick.saturating_sub(*at)>=RETRY_FRAMES));
        if let Some(goal) = request {
            brain.safety.requested.insert(id,(goal,tick));
            out.want(id,0,goal);
        }
        brain.safety.plans.insert(id,request);
    }
}

/// A taskless/stalled unit should not remain outside friendly territory
/// indefinitely. This is a return journey, not a replacement for normal
/// scouting, assault staging, local defence, native service or specialist work.
pub(super) fn recall_orphans(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    if now%15!=0 {return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut anchors:Vec<Cell>=brain.census.yard_cells.iter().chain(brain.census.refinery_cells.iter())
        .copied().collect();
    if let Some(home)=brain.census.base_cell {anchors.push(home);}
    if anchors.is_empty(){
        // Field-only operations can still retreat towards a living friendly
        // formation. Its coordinate is an anchor, not a fabricated base.
        if let Some(cell)=brain.census.rally{anchors.push(cell);}
    }
    anchors.sort_unstable();anchors.dedup();
    let mut posts:Vec<Cell>=brain.census.rally.into_iter().collect();
    for &(x,y) in &anchors {
        for r in [3i32,5,8] {
            for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
                if let (Ok(x),Ok(y))=(u16::try_from(i32::from(x)+dx),u16::try_from(i32::from(y)+dy)) {
                    if obs.is_cell_in_playfield(x,y) && obs.is_ground_walkable(x,y) {
                        posts.push((x,y));
                    }
                }
            }
        }
    }
    posts.sort_unstable();posts.dedup();
    let units:Vec<_>=brain.census.units.iter().copied().filter(|u|
        u.controllable() && ground_actor(rules,obs,u)
        && !u.traits.yard_maker && !u.traits.harvester && !u.traits.spawned
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && !obs.is_deployed(u.entity_id)
        && obs.inside_transport(u.entity_id).is_none()).collect();
    let live:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
    brain.safety.orphan_progress.retain(|id,_|live.contains(id));
    brain.safety.return_jobs.retain(|id,_|live.contains(id));
    brain.safety.abandoned.retain(|id|live.contains(id));
    brain.safety.return_retry_after.retain(|id,end|live.contains(id) && now<*end);
    let mut issued=0;
    for unit in units {
        let id=unit.entity_id;
        let service=obs.own_repair_service(rules,id) || brain.safety.wounded.contains(&id);
        let occupied=brain.tracked.tasks.get(id).is_some()
            // A native object-target mission may have no cell destination
            // and outlive its bookkeeping lease. The final safety review
            // still cancels unsafe entry; orphan recall is not that review.
            || ((unit.traits.engineer||unit.traits.spy||unit.traits.occupier)
                && native_capture_target(obs,&unit).is_some())
            ||super::super_ops::owns_strike_actor(brain,id)
            ||brain.specialist_waypoints.contains_key(&id)
            || super::advance::ordinary::member(brain, id)
            || brain.crate_claims.contains_key(&id) || brain.crate_returns.contains_key(&id)
            || brain.asset_guards.contains_key(&id)
            || brain.cover_detail.values().any(|(actor,_,_)|*actor==id)
            || brain.mine_clearance.get(&id).is_some_and(|lease|now<lease.until)
            || brain.recon.sweeping(id)
            || brain.recon.destination(id).is_some()
            || brain.joint_ops.reserves(id) || brain.asset_ops.has_muster(id)
            || brain.specialist_shuttles.contains_key(&id)
            || brain.specialist_shuttles.values().any(|t|t.has_passenger(id))
            || super::advance::siege_member(brain,now,id)
            || brain.charge_rotating.contains_key(&id)
            || brain.repair_ifv_pending.get(&id).is_some_and(|end|now<*end)
            || super::advanced::repair_ifv_loaded(rules,obs,&brain.census,id);
        let failed_specialist=(unit.traits.engineer||unit.traits.spy)
            &&brain.safety.specialist_returning(id);
        if service || (occupied&&!failed_specialist) {
            brain.safety.return_jobs.remove(&id);
            brain.safety.orphan_progress.remove(&id);
            brain.safety.abandoned.remove(&id);
            continue;
        }
        let home=anchors.iter().any(|a|distance(*a,unit.cell)<=12);
        if home&&(!(unit.traits.engineer||unit.traits.spy)
            ||!brain.safety.specialist_returning(id)
            ||!covered(&envelopes(rules,obs,id,&visible,true),unit.cell)){
            brain.safety.return_jobs.remove(&id);
            brain.safety.orphan_progress.remove(&id);
            if brain.safety.abandoned.remove(&id) {
                brain.tracked.cancel_for_safety(id);
                out.review_retain_orders(|o|o.actor!=id);
                if native_goal(obs,&unit).is_some()||obs.own_destination_object(id).is_some(){
                    out.review_push_order(Order{actor:id,goal:Goal::Stop});
                }
            }
            continue;
        }
        let actual=obs.attack_target(id).filter(|target|
            visible.iter().any(|e|e.entity_id==*target) && obs.can_hurt(rules,id,*target));
        let firing=actual.is_some_and(|target|obs.engage(rules,id,target)==Engage::Ready);
        let dest=obs.destination(id);
        let intent=out.orders.iter().find(|o|o.actor==id).map(|o|o.goal);
        let proposed=match intent {
            Some(Goal::Move{cell}|Goal::AttackMove{cell}|Goal::GuardAt{cell})=>Some(cell),
            Some(Goal::Attack{target})=>obs.observed_object_cell(target),
            _=>None,
        };
        let new_goal=proposed.is_some_and(|cell|Some(cell)!=dest
            && orders::reachable(rules,obs,id,cell));
        let state=brain.safety.orphan_progress.entry(id).or_insert((unit.cell,dest,now));
        // Mere repeated reissues to the same cell are not progress.
        if state.0!=unit.cell {
            *state=(unit.cell,dest,now);
        } else {
            state.1=dest;
        }
        let stationary=now.saturating_sub(state.2);
        let stalled=stationary>=if dest.is_some(){450}else{240};
        let returning=brain.safety.return_jobs.get(&id).copied();
        let abandoned=brain.safety.abandoned.contains(&id);
        // A coherent main force which is currently holding a front need
        // not march home solely because it has no individual target.
        let formation=brain.squads.squad(Role::Attack).is_some_and(|team|
            team.members.contains(&id) && brain.push_target.is_some_and(|(_,_,front)|
                distance(front,unit.cell)<=20)
                && brain.census.units.iter().any(|v|v.entity_id!=id
                    && team.members.contains(&v.entity_id) && brain.census.available(v)
                    && distance(v.cell,unit.cell)<=8));
        if returning.is_none() && !abandoned
            && (unit.in_service() || firing || (new_goal && stationary<900) || formation || !stalled)
        {continue;}
        if returning.is_none() && brain.safety.return_retry_after.contains_key(&id) {
            if !(unit.traits.engineer||unit.traits.spy){brain.safety.abandoned.remove(&id);}
            continue;
        }
        let guns=envelopes(rules,obs,id,&visible,true);
        // Mere absence of a current task is not a safety failure. A
        // combatant on a safe field should remain available for the next
        // local/front assignment, not acquire a compulsory trip home.
        // Explicitly failed jobs and already started returns keep recovery.
        if returning.is_none()&&!abandoned&&unit.traits.combat
            &&!unit.traits.engineer&&!unit.traits.spy
            &&dest.is_none()&&intent.is_none()&&actual.is_none()
            &&!covered(&guns,unit.cell){
            brain.safety.orphan_progress.remove(&id);
            continue;
        }
        let safe=|cell:Cell| valid_cell(rules,obs,&unit,cell)
            && safe_leg(&guns,unit.cell,cell,true) && !covered(&guns,cell);
        if let Some((post,last,progress))=returning {
            if distance(unit.cell,post)<=4&&!covered(&guns,unit.cell) {
                brain.safety.return_jobs.remove(&id);
                brain.safety.abandoned.remove(&id);
                brain.safety.orphan_progress.remove(&id);
                continue;
            }
            let improved=distance(unit.cell,post)<distance(last,post);
            if !safe(post) || (!improved&&now.saturating_sub(progress)>=450) {
                brain.safety.return_jobs.remove(&id);
                if unit.traits.engineer||unit.traits.spy{brain.safety.abandoned.insert(id);}
                else{brain.safety.abandoned.remove(&id);}
                brain.safety.return_retry_after.insert(id,now.saturating_add(240));
                continue;
            }
            if improved{brain.safety.return_jobs.insert(id,(post,unit.cell,now));}
            brain.tracked.hold(id,now.saturating_add(30));
            brain.avoid_retreat_until.insert(id,now.saturating_add(30));
            if dest==Some(post) && intent.is_none() {continue;}
            if issued>=4 {continue;}
            if orders::admits(rules,obs,id,&Goal::Move{cell:post}) {
                out.review_retain_orders(|o|o.actor!=id);
                out.review_push_order(Order{actor:id,goal:Goal::Move{cell:post}});
                out.allow_disengagement(id,Goal::Move{cell:post});
                issued+=1;
            }
            continue;
        }
        // Do not replace an active, useful native service/docking mission
        // even if its destination is represented by an object instead of a cell.
        if unit.in_service() && !abandoned {continue;}
        if issued>=4 {continue;}
        if let Some(post)=posts.iter().copied().filter(|p|safe(*p))
            .min_by_key(|p|(distance(unit.cell,*p),*p)) {
            let goal=Goal::Move{cell:post};
            if !orders::admits(rules,obs,id,&goal){continue;}
            brain.tracked.cancel_for_safety(id);
            brain.tracked.hold(id,now.saturating_add(30));
            brain.avoid_retreat_until.insert(id,now.saturating_add(30));
            brain.safety.abandoned.remove(&id);
            brain.safety.return_jobs.insert(id,(post,unit.cell,now));
            out.review_retain_orders(|o|o.actor!=id);
            out.review_push_order(Order{actor:id,goal});
            out.allow_disengagement(id,goal);
            issued+=1;
            log::info!("auto play: v61_return_home tick={now} actor={id} post={post:?} failed_job={abandoned}");
        } else {
            // Overlapping weapons or a bridge can invalidate every direct
            // rear leg. Move locally away from fire before retrying the rear.
            if abandoned&&(unit.traits.engineer||unit.traits.spy){
                if !covered(&guns,unit.cell){
                    brain.safety.abandoned.remove(&id);
                    brain.safety.return_retry_after.insert(id,now.saturating_add(120));
                    // Capture/Enter may carry only an object navigation
                    // pointer. Removing the ledger does not cancel it.
                    if dest.is_some()||native_goal(obs,&unit).is_some()
                        ||obs.own_destination_object(id).is_some(){
                        brain.tracked.cancel_for_safety(id);
                        out.review_retain_orders(|o|o.actor!=id);
                        out.review_push_order(Order{actor:id,goal:Goal::Stop});
                    }
                    continue;
                }
                let rear=anchors.iter().min_by_key(|at|distance(**at,unit.cell))
                    .copied().unwrap_or(unit.cell);
                if let Some(post)=retreat_step(rules,obs,&unit,&guns,rear,false)
                    .or_else(||front_escape_step(rules,obs,&unit,&guns,rear,false)){
                    let goal=Goal::Move{cell:post};
                    if obs.destination(id)!=Some(post)&&orders::admits(rules,obs,id,&goal){
                        brain.tracked.cancel_for_safety(id);
                        brain.tracked.hold(id,now.saturating_add(30));
                        out.review_retain_orders(|o|o.actor!=id);
                        out.review_push_order(Order{actor:id,goal});
                        out.allow_disengagement(id,goal);
                        issued+=1;
                    }
                    continue;
                }
                brain.safety.return_retry_after.insert(id,now.saturating_add(120));
                continue;
            }
            // No reachable safe home on this island. Don't manufacture a
            // cross-water destination or keep a known-dead specialist job.
            brain.safety.abandoned.remove(&id);
            brain.safety.return_retry_after.insert(id,now.saturating_add(240));
            if abandoned {
                out.review_retain_orders(|o|o.actor!=id);
                out.review_push_order(Order{actor:id,goal:Goal::Stop});
            }
        }
    }
}

/// Ordinary front-line actors do not acquire a raider lease merely by staging.
/// Outside an approved operation, however, they must not independently pursue
/// a target into a live heavy gunline. Keep actual local defensive shots and
/// safe standoff fire. This is not an extra ownership/retreat state.
fn front_bad(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    guns: &[Envelope], goal: Goal) -> bool {
    match goal {
        Goal::Attack {target} => {
            if obs.observed_object_cell(target).is_some() && obs.is_hostile(target)
                && obs.engage(rules,unit.entity_id,target)==Engage::Ready
                && obs.entity_type(rules,target).is_some_and(|ty|
                    ty.category != ObjectCategory::Building)
                && (tactics::psychic_immune(rules,obs,unit.entity_id)
                    || tactics::controller_covering(rules,obs,unit.cell).is_none())
            { return false; }
            unsafe_goal(rules,obs,unit,guns,goal)
        }
        Goal::AttackMove {..} | Goal::Move {..} | Goal::GuardAt {..}
            | Goal::AttackCell {..} => unsafe_goal(rules,obs,unit,guns,goal),
        _ => false,
    }
}

/// An ordinary healthy tank already in firing range, with two other
/// locally ready armoured guns, is a real combat contact rather than a
/// new lone approach. No exemption follows it outside the current range.
pub(super) fn ready_battery_contact<'u>(
    rules:&RuleSet,obs:&Observation<'_>,unit:&Unit,allies:impl Iterator<Item=&'u Unit>,
    goal:Goal,
)->bool {
    let Goal::Attack{target}=goal else{return false;};
    let id=unit.entity_id;
    if !matches!(unit.slot,Slot::Vehicle|Slot::Infantry)
        || !unit.traits.combat || !unit.controllable() || unit.in_service()
        || unit.traits.irreplaceable || unit.traits.yard_maker || unit.traits.harvester
        || unit.traits.suicide || !obs.visible_enemy_contains(target)
        || obs.visible_enemy_invulnerable(target) || obs.out_of_ammo(id)
        || !obs.can_hurt(rules,id,target)
        || obs.visible_liberation_target(target).is_some()
        || !obs.entity_type(rules,target).is_some_and(|ty|
            super::siege_counter::dangerous_battery(rules,ty))
        || !obs.visible_enemy_building_operational(rules,target)
        || obs.engage(rules,id,target)!=Engage::Ready
    {return false;}
    if !tactics::psychic_immune(rules,obs,id)
        && tactics::controller_covering(rules,obs,unit.cell).is_some() {return false;}
    // A real standoff shot doesn't need two arbitrary nearby tank bodies.
    // In the gun line require the same conservative local exchange as kite.
    if firing_here(rules,obs,unit,target) {return true;}
    tactics::favourable_ready_trade(rules,obs,id,target,unit.cell,
        allies.filter(|u|u.controllable() && !u.in_service() && u.traits.combat
            && distance(u.cell,unit.cell)<=12).map(|u|u.entity_id))
}

pub(super) fn supported_ready_fire(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    unit:&Unit,goal:Goal)->bool {
    let counter=matches!(goal,Goal::Attack{target} if brain.tracked.tasks.get(unit.entity_id)
        .is_some_and(|j|j.kind==super::tasks::JobKind::Counter&&j.target==Some(target)));
    !brain.director.recovering_under_fire() && !brain.mobilization.active()
        && (brain.census.main_available(unit)||counter)
        && !brain.charge_released.contains_key(&unit.entity_id)
        && ready_battery_contact(rules,obs,unit,brain.census.units.iter()
            .filter(|other|brain.census.main_available(other)
                || matches!(goal,Goal::Attack{target} if brain.tracked.tasks.get(other.entity_id)
                    .is_some_and(|j|j.kind==super::tasks::JobKind::Counter&&j.target==Some(target)))),goal)
}

/// Psychic control is not a hit-point trade. Apply this check to all
/// controllable ground combatants and fighting ships, including siege and
/// detached owners that the older ordinary-front review deliberately skips.
/// A conservative straight-line estimate of the first firing position.
    /// Actual pathfinding and native weapon admission still decide the shot.
pub(super) fn approach_post(from:Cell,to:Cell,reach:i32)->Cell{
    let dx=i64::from(from.0)-i64::from(to.0);
    let dy=i64::from(from.1)-i64::from(to.1);
    let square=(dx*dx+dy*dy) as u64;
    let root=square.isqrt();
    let d=(root+if root*root<square{1}else{0}).max(1) as i64;
    let step=(d-i64::from(reach.saturating_sub(1).max(0))).max(0);
    let component=|a:u16,b:u16|(i64::from(a)+(i64::from(b)-i64::from(a))*step/d) as u16;
    (component(from.0,to.0),component(from.1,to.1))
}

/// A Counter task is a real specialist mission, not a safety exemption.
/// Only a currently *ready*, native-active or proposed damage cohort that may finish the
/// visible controller within the next native response interval may retain
/// its Attack despite the target controller's own exposure envelope.
/// This is an estimate to decide whether to cancel fire, not a hit receipt;
/// every other observed controller remains an active safety constraint.
fn counter_finish_window(hp:i32,output90_milli:u64,horizon:u64)->bool{
    hp>0 && horizon>0 && output90_milli.saturating_mul(horizon)
        >= (hp as u64).saturating_mul(90_000)
}

// A ready *stationary* shot outside the controller's observed real reach is
// not a sacrifice cohort. The target's planning buffer alone must not cancel
// that shot. Other controllers (including remembered fixed ones), independent
// batteries and the already active native route still retain their vetoes.
fn standoff_post_safe(at:Cell,route:&[Cell],target:Envelope,
    others:&[Envelope],batteries:&[Envelope])->bool {
    !covered(std::slice::from_ref(&target),at)
        && !covered(others,at) && !covered(batteries,at)
        && route_prefix_safe(std::slice::from_ref(&target),at,route,false)
        && route_prefix_safe(others,at,route,false)
        && route_prefix_safe(batteries,at,route,false)
}

pub(super) fn ready_mobile_standoff(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,id:u64,target:u64)->bool {
    if !super::p3_standoff_enabled()
        || !brain.safety.control_guns.iter().any(|(other,_)|*other==target) {return false;}
    let Some(u)=brain.census.unit(id)else{return false;};
    if !brain.census.main_available(u)||!ground_recovery_unit(rules,obs,u)
        ||u.health_permille<500||brain.tracked.tasks.get(id).is_some()
        ||brain.safety.reserved(rules,obs,u)||brain.census.factory_handoffs.contains_key(&id)
        ||brain.joint_ops.reserves(id)||brain.charge_released.contains_key(&id)
        ||brain.crate_claims.contains_key(&id)||brain.crate_returns.contains_key(&id)
        ||brain.specialist_shuttles.contains_key(&id)
        ||super::advance::charge_member(brain,obs.tick(),id)
        ||obs.own_warp_in_progress(id)||obs.own_repair_service(rules,id)
        ||!tactics::ready_control_standoff(rules,obs,id,target,u.cell) {return false;}
    let Some(at)=obs.observed_object_cell(target)else{return false;};
    let Some(reach)=tactics::actor_control_reach(rules,obs,target)else{return false;};
    // Also respect a controller's other modeled harmful weapon, if longer.
    let real=Envelope{at,reach:reach.max(tactics::danger_reach_against(rules,obs,target,id))};
    let others:Vec<_>=brain.safety.control_guns.iter().filter(|(other,_)|*other!=target)
        .map(|(_,gun)|*gun).collect();
    let seen:Vec<_>=obs.visible_enemy_entities().filter(|e|e.entity_id!=target
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building))
        .collect();
    let batteries=envelopes(rules,obs,id,&seen,false);
    // Only the continuing native Attack's route belongs to this shot. A
    // proposed new ready Attack supersedes an unrelated old destination.
    let route=if obs.attack_target(id)==Some(target)
        && u.mission.known()==Some(MissionType::Attack){obs.own_route_prefix(id)}else{Vec::new()};
    standoff_post_safe(u.cell,&route,real,&others,&batteries)
}

pub(super) fn controller_shot_allowed(brain:&AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,id:u64,target:u64,at:Cell,reach:i32)->bool {
    if super::p3_standoff_enabled() && brain.census.unit(id).is_some_and(|u|
        brain.census.main_available(u)&&ground_recovery_unit(rules,obs,u)
        &&brain.tracked.tasks.get(id).is_none()) {
        return ready_mobile_standoff(brain,rules,obs,id,target);
    }
    // Preserve the established specialist and explicit legacy path. Risky
    // Counter fire still needs its existing group approval at final review.
    tactics::ready_control_standoff(rules,obs,id,target,at)
        ||tactics::actual_threat_reach(rules,obs,id,target)>reach+1
}

fn ready_standoff_attacks(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    proposed:&BTreeMap<u64,Goal>,preempted:&BTreeMap<u64,Option<Goal>>)
    ->BTreeSet<(u64,u64)> {
    let mut shots=BTreeSet::new();
    if !super::p3_standoff_enabled()||brain.safety.control_guns.is_empty(){return shots;}
    for u in brain.census.units.iter().filter(|u|brain.census.main_available(u)
        &&!preempted.contains_key(&u.entity_id)) {
        let id=u.entity_id;
        // At most two candidates per actor; do not scan actor x enemy pairs.
        for goal in [native_goal(obs,u),proposed.get(&id).copied()].into_iter().flatten(){
            if let Goal::Attack{target}=goal {
                if !shots.contains(&(id,target))&&ready_mobile_standoff(brain,rules,obs,id,target){
                    shots.insert((id,target));
                }
            }
        }
    }
    shots
}

fn ready_counter_commitments(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    proposed:&BTreeMap<u64,Goal>,preempted:&BTreeMap<u64,Option<Goal>>)
    ->BTreeMap<u64,BTreeSet<u64>>{
    // Most frames have no active Counter job. Avoid performing an enemy-control
    // scan (and a squad scan for every controller) in ordinary engagements.
    let counter_actors:Vec<_>=brain.census.units.iter().filter(|u|
        brain.tracked.tasks.get(u.entity_id)
            .is_some_and(|j|j.kind==super::tasks::JobKind::Counter && j.target.is_some())
        || (!super::p3_standoff_enabled()&&!brain.safety.control_guns.is_empty()&&brain.census.main_available(u)
            &&proposed.get(&u.entity_id).map_or_else(||
                obs.attack_target(u.entity_id).is_some(),|g|matches!(g,Goal::Attack{..}))))
        .collect();
    if counter_actors.is_empty(){return BTreeMap::new();}
    let controllers:Vec<_>=obs.visible_enemy_entities().filter_map(|e|{
        if obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building
                && !obs.visible_enemy_building_operational(rules,e.entity_id)){return None;}
        let reach=tactics::actor_control_reach(rules,obs,e.entity_id)?;
        (reach>0).then_some((e.entity_id,Envelope{at:e.cell,reach:reach.saturating_add(1)}))
    }).collect();
    if controllers.is_empty(){return BTreeMap::new();}
    // A credible anti-controller burst is not a blanket license to ignore
    // independent operational defensive towers in the same firing position.
    let batteries:Vec<_>=obs.visible_enemy_entities().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building)
            &&obs.visible_enemy_building_operational(rules,e.entity_id)).collect();
    let mut commits=BTreeMap::new();
    for &(target,_) in &controllers{
        let Some(hp)=obs.health(target).filter(|hp|*hp>0)else{continue;};
        if obs.visible_enemy_invulnerable(target){continue;}
        let others:Vec<_>=controllers.iter().filter(|(id,_)|*id!=target)
            .map(|(_,gun)|*gun).collect();
        let other_batteries:Vec<_>=batteries.iter().copied().filter(|e|
            e.entity_id!=target).collect();
        let mut members=BTreeSet::new();
        let mut output=0u64;
        for &u in &counter_actors{
            let id=u.entity_id;
            if !u.controllable()||u.in_service()||!u.traits.combat
                ||preempted.contains_key(&id)
                ||!(ground_actor(rules,obs,u)||u.slot==Slot::Ship)
                ||u.health_permille<500||obs.out_of_ammo(id)
                ||obs.own_repair_service(rules,id)
                ||brain.safety.reserved(rules,obs,u)
                ||!(brain.tracked.tasks.get(id).is_some_and(|job|
                    job.kind==super::tasks::JobKind::Counter&&job.target==Some(target))
                    ||(!super::p3_standoff_enabled()&&brain.census.main_available(u)
                        &&brain.tracked.tasks.get(id).is_none()
                        &&tactics::ready_control_standoff(rules,obs,id,target,u.cell)))
                ||!proposed.get(&id).map_or_else(||
                    obs.attack_target(id)==Some(target)
                        &&u.mission.known()==Some(MissionType::Attack),
                    |goal|*goal==(Goal::Attack{target}))
                ||obs.engage(rules,id,target)!=Engage::Ready
                ||!obs.can_contribute_attack(rules,id,target)
                ||!safe_leg(&others,u.cell,u.cell,false)
            {continue;}
            if !safe_leg(&envelopes(rules,obs,id,&other_batteries,false),
                u.cell,u.cell,false){continue;}
            let fire=obs.known_direct_counter_fire(rules,id,target);
            if fire.uncertain||fire.output90_milli==0{continue;}
            members.insert(id);
            output=output.saturating_add(fire.output90_milli);
        }
        let horizon=super::advance::controller_response_horizon(rules,obs,target);
        if counter_finish_window(hp,output,horizon)&&!members.is_empty(){
            if obs.tick()%150==0 {
                log::info!("auto play: u28_counter_commitment tick={} target={target} ready_shooters={} projected90_milli={output} horizon={horizon} target_hp={hp}",
                    obs.tick(),members.len());
            }
            commits.insert(target,members);
        }
    }
    commits
}

fn route_prefix_safe(guns:&[Envelope],from:Cell,route:&[Cell],escape:bool)->bool{
    let mut last=from;
    for &next in route{
        if next==last{continue;}
        if !safe_leg(guns,last,next,escape){return false;}
        last=next;
    }
    true
}

/// One observation owner for planning and final control review. Do not query
/// unseen live power, weapons or controller positions. A visible disabled
/// source is suppressed now, but its previous capability remains a possible
/// hazard when it next goes into fog. A fully observed empty footprint can
/// retire it. This is conservative memory, not proof of hidden live fire.
pub(super) fn observe_controllers(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    if brain.safety.control_observed_at==Some(now){return;}
    brain.safety.control_observed_at=Some(now);
    let mut live=Vec::new();
    let mut seen=BTreeSet::new();
    let mut pairs=BTreeSet::new();
    let sample_pairs=now%15==0;
    for e in obs.visible_enemy_entities(){
        if !obs.naval_contact_visible(e.entity_id){continue;}
        if sample_pairs {
            if let Some(controller)=obs.visible_liberation_target(e.entity_id)
                .filter(|id|obs.naval_contact_visible(*id)){
                pairs.insert((e.entity_id,controller));
            }
        }
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let fixed=ty.category==ObjectCategory::Building;
        if fixed {seen.insert(e.entity_id);}
        let Some(reach)=tactics::actor_control_reach(rules,obs,e.entity_id).filter(|r|*r>0)
            else{continue;};
        let gun=Envelope{at:e.cell,reach:reach.saturating_add(2)};
        live.push((e.entity_id,gun));
        if fixed {
            brain.safety.control_memory.insert(e.entity_id,FixedControl{
                gun,foundation:ty.foundation.dimensions(),last_seen:now,needs_sensor:ty.cloakable,
            });
        }
    }
    if sample_pairs {
        for &(victim,controller) in pairs.difference(&brain.safety.observed_control_pairs){
            log::info!("auto play: ap020_control_observed tick={now} victim={victim} controller={controller}");
        }
        for &(_,controller) in &pairs {
            brain.safety.control_response_after.insert(controller,now.saturating_add(900));
        }
        brain.safety.observed_control_pairs=pairs;
    }
    brain.safety.control_response_after.retain(|id,end|now<*end&&!obs.owns_object(*id));
    while brain.safety.control_response_after.len()>2048 {
        let Some(id)=brain.safety.control_response_after.iter().min_by_key(|(id,end)|(**end,**id)).map(|(&id,_)|id)else{break;};
        brain.safety.control_response_after.remove(&id);
    }
    brain.safety.control_memory.retain(|id,m|
        m.retain_contact(obs.owns_object(*id),seen.contains(id),|at|
            obs.is_cell_visible(at.0,at.1)&&(!m.needs_sensor||obs.naval_contact_sensed_at(at))));
    // Bound historical records independently of age. Prefer retaining the
    // most recent contacts on overflow and make the loss of knowledge explicit.
    while brain.safety.control_memory.len()>2048 {
        let Some(old)=brain.safety.control_memory.iter().min_by_key(|(id,m)|(m.last_seen,**id)).map(|(&id,_)|id)
            else{break;};
        brain.safety.control_memory.remove(&old);
        log::warn!("auto play: ap020_control_memory_limit tick={now} actor={old}");
    }
    live.extend(brain.safety.control_memory.iter().filter(|(id,_)|!seen.contains(*id))
        .map(|(&id,m)|(id,m.gun)));
    brain.safety.control_guns=live;
}

impl Director{
    pub(super) fn recent_control_response(&self,id:u64,now:u64)->bool{
        self.control_response_after.get(&id).is_some_and(|end|now<*end)
    }

    /// The already observed current and remembered fixed control envelopes.
    /// Planning callers use this same snapshot; no extra sight or hidden
    /// object lookup, and no cross-frame positive route cache.
    pub(super) fn control_envelopes(&self)->Vec<Envelope>{
        self.control_guns.iter().map(|(_,gun)|*gun).collect()
    }

    pub(super) fn known_control_leg(&self,rules:&RuleSet,obs:&Observation<'_>,id:u64,
        from:Cell,to:Cell,escape:bool)->bool{
        tactics::psychic_immune(rules,obs,id)||self.control_guns.iter().all(|(_,g)|
            safe_leg(std::slice::from_ref(g),from,to,escape))
    }
}

fn review_control_exposure(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    proposed:&BTreeMap<u64,Goal>,replacements:&mut BTreeMap<u64,Option<Goal>>,
    ready_counters:&BTreeMap<u64,BTreeSet<u64>>,standoff:&BTreeSet<(u64,u64)>)
    ->Option<(u64,BTreeSet<u64>)>{
    let now=obs.tick();
    observe_controllers(brain,rules,obs);
    let controllers=brain.safety.control_guns.clone();
    if controllers.is_empty(){return None;}
    let guns:Vec<_>=controllers.iter().map(|(_,g)|Envelope{at:g.at,reach:g.reach}).collect();
    let approved=super::advance::reviewed_controller_commitment(brain,rules,obs,|id,target|{
        let goal=if let Some(replacement)=replacements.get(&id){*replacement}
            else{proposed.get(&id).copied().or_else(||
                brain.census.unit(id).and_then(|u|native_goal(obs,u)))};
        goal==Some(Goal::Attack{target})
    });
    let mut revoked=BTreeSet::new();
    let other_guns:Vec<_>=controllers.iter().filter(|(id,_)|
        approved.as_ref().is_none_or(|(target,_)|id!=target))
        .map(|(_,g)|Envelope{at:g.at,reach:g.reach}).collect();
    let units:Vec<_>=brain.census.units.iter().copied().filter(|u|
        u.controllable()&&!u.in_service()
        &&(ground_actor(rules,obs,u)||u.slot==Slot::Ship)
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)
        &&(u.traits.combat||brain.specialist_shuttles.contains_key(&u.entity_id)
            ||obs.destination(u.entity_id).is_some()
            ||obs.own_destination_object(u.entity_id).is_some())
        &&!tactics::psychic_immune(rules,obs,u.entity_id)
        &&!obs.own_warp_in_progress(u.entity_id)
        &&!obs.own_repair_service(rules,u.entity_id)).collect();
    for u in units{
        let id=u.entity_id;
        let at=u.cell;
        let exposed=covered(&guns,at);
        let prior=replacements.get(&id).copied().flatten();
        let next=prior.or_else(||(!replacements.contains_key(&id))
            .then(||proposed.get(&id).copied()).flatten());
        // Review new orders and exposed units immediately. Only a
        // non-exposed ongoing mission may use the staggered cadence.
        // Every-frame check for a ship or nearby route (the native prefix
        // is at most 24 steps). Distant ordinary actors remain staggered.
        let near=guns.iter().any(|g|distance(g.at,at)<=g.reach.saturating_add(26));
        if !exposed&&!near&&u.slot!=Slot::Ship&&next.is_none()&&now%5!=id%5{continue;}
        let native=native_goal(obs,&u);
        let route=if near&&native.is_some(){obs.own_route_prefix(id)}else{Vec::new()};
        let route_bad=!route_prefix_safe(&guns,at,&route,true);
        let legal=|p:Cell|if u.slot==Slot::Ship{
            obs.known_water_cell(p.0,p.1)&&orders::reachable(rules,obs,id,p)
        }else{valid_cell(rules,obs,&u,p)};
        // A retreat chosen by the final psychic review must not run into
        // a second, conventional gunline after front review has finished.
        let retreat_guns=exposed.then(||{
            let seen:Vec<_>=obs.visible_enemy_entities().collect();
            let mut all=envelopes(rules,obs,id,&seen,true);
            all.extend(guns.iter().copied());
            all
        });
        let safe_motion=|p:Cell|{
            let all=retreat_guns.as_deref().unwrap_or(&guns);
            safe_leg(all,at,p,true)||(exposed&&escape_reduces(all,at,p))
        };
        let leaving=|p:Cell|p!=at&&safe_motion(p)&&legal(p);
        let approved_attack=|target:u64|{
            // Ships need no sacrifice exception: actual safe ready fire
            // already passes below. Never forecast a naval group through a
            // known controller and let ships feed it one at a time.
            if u.slot==Slot::Ship||!u.traits.combat{return false;}
            standoff.contains(&(id,target))
            || (ready_counters.get(&target).is_some_and(|ids|ids.contains(&id))
                &&controllers.iter().filter(|(other,_)|*other!=target).all(|(_,g)|
                    safe_leg(std::slice::from_ref(g),at,at,false)))
            || approved.as_ref().is_some_and(|(t,ids)|
                *t==target&&ids.contains(&id)&&obs.observed_object_cell(target).is_some_and(|cell|{
                    let post=if obs.engage(rules,id,target)==Engage::Ready{at}
                        else{approach_post(at,cell,tactics::effective_reach_against(rules,obs,id,target))};
                    safe_leg(&other_guns,at,post,false)
                }))};
        if let Some((target,ids))=&approved{
            if ids.contains(&id)&&!approved_attack(*target){revoked.insert(id);}
        }
        let bad=|g:Goal|match g{
            Goal::Move{cell}=>!safe_motion(cell),
            Goal::AttackCell{cell} if obs.is_cell_visible(cell.0,cell.1)
                && obs.wall_at(rules,cell.0,cell.1) =>
                !super::capture_access::can_fire_wall_from(rules,obs,id,at,cell)
                    || !safe_leg(&guns,at,at,false),
            Goal::AttackMove{cell}|Goal::GuardAt{cell}|Goal::AttackCell{cell}=>
                !safe_leg(&guns,at,cell,false),
            Goal::Attack{target}=>if approved_attack(target)||super::super_ops::protected_commitment(brain,obs,id,target){
                false
            }else if obs.engage(rules,id,target)==Engage::Ready{
                exposed
            }else{obs.observed_object_cell(target).is_some_and(|p|{
                let post=approach_post(at,p,tactics::effective_reach_against(rules,obs,id,target));
                !safe_leg(&guns,at,post,false)
            })},
            Goal::Enter{target}|Goal::MoveToObject{target}|Goal::Capture{target}=>
                obs.observed_object_cell(target).is_some_and(|p|!safe_leg(&guns,at,p,false)),
            _=>exposed,
        };
        let native_exit=!route_bad&&matches!(native,Some(Goal::Move{cell}) if leaving(cell));
        let native_bad=(route_bad&&!matches!(native,Some(Goal::Attack{target})
                if approved_attack(target)||super::super_ops::protected_commitment(brain,obs,id,target)))
            ||(!native_exit&&native.is_some_and(bad))
            ||(exposed
                &&!matches!(native,Some(Goal::Attack{target}) if approved_attack(target)
                    ||super::super_ops::protected_commitment(brain,obs,id,target))
                &&!obs.destination(id).is_some_and(leaving))
            ||(!matches!(native,Some(Goal::Attack{..}))
                &&obs.destination(id).is_some_and(|p|p!=at&&!safe_motion(p)));
        let next_bad=next.is_some_and(|g|bad(g)||(route_bad&&Some(g)==native
            &&!matches!(g,Goal::Attack{target} if approved_attack(target)
                ||super::super_ops::protected_commitment(brain,obs,id,target))));
        if brain.trace==Some(id)&&(native_bad||next_bad||now%150==0){
            log::info!("auto play: p3_control_review tick={now} actor={id} exposed={exposed} native={native:?} next={next:?} native_bad={native_bad} next_bad={next_bad} route_bad={route_bad} standoff_native={} standoff_next={}",
                matches!(native,Some(Goal::Attack{target}) if standoff.contains(&(id,target))),
                matches!(next,Some(Goal::Attack{target}) if standoff.contains(&(id,target))));
        }
        if !native_bad&&!next_bad{continue;}
        if next_bad&&!native_bad{
            if let Some((_,ids))=&approved{
                if ids.contains(&id){revoked.insert(id);}
            }
            if let Some(g)=next.filter(|g|Some(*g)!=native){
                brain.tracked.discard_unsubmitted(now,id,g);
            }
            replacements.insert(id,None);continue;
        }
        if !next_bad&&next.is_some_and(|g|matches!(g,Goal::Move{cell} if leaving(cell))
            ||matches!(g,Goal::Attack{..})){continue;}
        if let Some((_,ids))=&approved{
            if ids.contains(&id){revoked.insert(id);}
        }
        // A previously accepted outward movement is not a failed attack.
        if native_exit{
            if next_bad{replacements.insert(id,None);}
            continue;
        }
        let mut best=None;
        // Outside the envelope there is no retreat search: only cancel
        // the unsafe pursuit. This removes up to 40 path probes per veto.
        for ring in [2i32,4,6,8,12].into_iter().filter(|_|exposed){
            for (dx,dy) in [(-ring,0),(ring,0),(0,-ring),(0,ring),
                (-ring,-ring),(-ring,ring),(ring,-ring),(ring,ring)]{
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
                    u16::try_from(i32::from(at.1)+dy))else{continue;};
                let p=(x,y);
                if !leaving(p){continue;}
                let rank=(exposure(retreat_guns.as_deref().unwrap_or(&guns),p),ring,p);
                if best.is_none_or(|old|rank<old){best=Some(rank);}
            }
        }
        // No observed native action and no escape candidate: Stop would not
        // change the position/mission, yet the old code restarted the 30-frame
        // hold every frame and reissued Stop every RETRY_FRAMES. This is not
        // useful rescue work and can suppress a later genuine Counter task.
        if exposed && futile_idle_stop(native,obs.destination(id),at,
            best.map(|(_,_,cell)|cell)) {
            if let Some(g)=next.filter(|_|next_bad) {
                brain.tracked.discard_unsubmitted(now,id,g);
            }
            if next.is_some(){replacements.insert(id,None);}
            brain.safety.idle_control_no_exit=brain.safety.idle_control_no_exit.saturating_add(1);
            continue;
        }
        // A safe current firing post outside the control range can wait for
        // a different target, without a repeated march into the controller.
        let goal=if exposed{best.map(|(_,_,cell)|Goal::Move{cell})
            .or_else(||native_bad.then_some(Goal::Stop))}
            else if native_bad{Some(Goal::Stop)}else{None};
        brain.tracked.cancel_for_safety(id);
        if u.slot==Slot::Ship{brain.maritime.tasks.remove(&id);}
        // Retain actual cargo, but abort this unsafe voyage instead of
        // fighting the same native route every time the ferry is reviewed.
        if let Some(trip)=brain.specialist_shuttles.get_mut(&id){trip.abort_route();}
        brain.tracked.hold(id,now.saturating_add(30));
        if route_bad&&now%30==id%30{
            log::info!("auto play: ap012_native_control_route tick={now} actor={id} ship={} prefix={}",u.slot==Slot::Ship,route.len());
        }
        let goal=goal.filter(|g|Some(*g)!=native
            &&brain.safety.requested.get(&id).is_none_or(|(old,t)|*old!=*g
                ||now.saturating_sub(*t)>=RETRY_FRAMES));
        if let Some(g)=goal{
            brain.safety.requested.insert(id,(g,now));
            if super::p3_continuity_enabled() && matches!(g,Goal::Move{..})
                && u.traits.combat && super::advance::ordinary::member(brain,id) {
                let until=now.saturating_add(150);
                let old=brain.avoid_retreat_until.entry(id).or_insert(until);
                *old=(*old).max(until);
            }
            log::info!("auto play: stable_u20_psychic_escape tick={now} actor={id} ship={} goal={g:?}",u.slot==Slot::Ship);
        }
        replacements.insert(id,goal);
    }
    if revoked.is_empty(){approved}
    else if let Some((_,ids))=approved{
        super::advance::reviewed_controller_commitment(brain,rules,obs,
            |id,_|ids.contains(&id)&&!revoked.contains(&id))
    }else{None}
}

fn review_front(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    proposed: &BTreeMap<u64,Goal>, replacements: &mut BTreeMap<u64,Option<Goal>>,
    ready_counters:&BTreeMap<u64,BTreeSet<u64>>,standoff:&BTreeSet<(u64,u64)>) {
    let tick = obs.tick();
    let batteries: Vec<_> = obs.visible_enemy_entities().filter(|e|
        obs.object_type(rules,e.type_id).is_some_and(|ty|
            (super::siege_counter::dangerous_battery(rules,ty)
                && (super::siege_counter::battery_reach(rules,ty)>=4
                    || tactics::mind_control_reach(rules,ty).is_some())
                && obs.visible_enemy_building_operational(rules,e.entity_id))
            || tactics::actor_control_reach(rules,obs,e.entity_id).is_some()
            || tactics::anti_infantry_standoff(rules,ty))).collect();
    brain.charge_released.retain(|id,target| brain.census.units.iter().any(|u|
        u.entity_id==*id && !u.hand) && (obs.attack_target(*id)==Some(*target)
        || proposed.get(id)==Some(&Goal::Attack {target:*target})));
    if batteries.is_empty() && brain.charge_released.is_empty() { return; }
    let units: Vec<_> = brain.census.units.iter().filter(|u| u.controllable()
        && ground_recovery_unit(rules,obs,u) && !u.traits.engineer
        && !replacements.contains_key(&u.entity_id)
        && (brain.census.available(u) || brain.census.borrowed_defenders.contains(&u.entity_id)
            || brain.charge_released.contains_key(&u.entity_id)
            || brain.tracked.tasks.get(u.entity_id).is_some_and(|j|j.kind==super::tasks::JobKind::Counter))
        && !u.in_service() && !obs.own_repair_service(rules,u.entity_id)
        && !super::advance::siege_member(brain,tick,u.entity_id)).copied().collect();
    let mut by_type = BTreeMap::new();
    for unit in &units {
        let id=unit.entity_id;
        let next=proposed.get(&id).copied();
        let native=native_goal(obs,unit);
        let gunner = obs.object_type(rules,unit.type_id).is_some_and(|ty|ty.gunner);
        let guns=by_type.entry((unit.type_id,obs.is_deployed(id),obs.own_elite(id),
            gunner.then_some(id))).or_insert_with(|| {
            let relevant: Vec<_> = batteries.iter().copied().filter(|e|
                obs.object_type(rules,e.type_id).is_some_and(|ty|
                    super::siege_counter::battery_reach(rules,ty)>=7
                    || tactics::mind_control_reach(rules,ty).is_some()
                    || tactics::effective_reach_against(rules,obs,e.entity_id,id)
                        > tactics::effective_reach_against(rules,obs,id,e.entity_id)))
                .collect();
            let mut guns=envelopes(rules,obs,id,&relevant,false);
            if unit.slot==Slot::Infantry {
                for e in &batteries {
                    if obs.object_type(rules,e.type_id).is_some_and(|ty|
                        tactics::anti_infantry_standoff(rules,ty)) {
                        let hostile=tactics::actual_threat_reach(rules,obs,e.entity_id,id);
                        let own=tactics::actual_threat_reach(rules,obs,id,e.entity_id);
                        if hostile>own+1 && obs.can_hurt(rules,e.entity_id,id) {
                            guns.push(Envelope{at:e.cell,reach:hostile+1});
                        }
                    }
                }
            }
            guns
        });
        let released=brain.charge_released.get(&id).copied();
        let committed_counter=|g:Goal|matches!(g,Goal::Attack{target}
            if standoff.contains(&(id,target))||ready_counters.get(&target).is_some_and(|ids|ids.contains(&id)));
        let bad=|g: Goal| {
            let ended=matches!(g,Goal::Attack {target} if Some(target)==released);
            !committed_counter(g) && (ended || (!guns.is_empty() && front_bad(rules,obs,unit,guns,g)
                && !matches!(g,Goal::Move {cell} if covered(guns,unit.cell)
                    && escape_reduces(guns,unit.cell,cell) && valid_cell(rules,obs,unit,cell))
                && !supported_ready_fire(brain,rules,obs,unit,g)))
        };
        let route_bad=!guns.is_empty()&&native.is_some_and(|g|
            !committed_counter(g)&&!supported_ready_fire(brain,rules,obs,unit,g))
            &&!route_prefix_safe(guns,unit.cell,&obs.own_route_prefix(id),true);
        let next_bad=next.is_some_and(|g|bad(g)||(route_bad&&Some(g)==native));
        let exposed=covered(guns,unit.cell);
        // A stopped tank under an operational battery is not safely staged.
        // Keep a real local mobile defensive shot while healthy, or a legal
        // outward move. Otherwise escape even if no new Attack was proposed.
        let psychic_exposed=!tactics::psychic_immune(rules,obs,id)
            && tactics::controller_covering(rules,obs,unit.cell).is_some();
        let mobile_shot=|g:Goal| matches!(g,Goal::Attack {target}
            if !psychic_exposed && unit.health_permille>=700 && obs.is_hostile(target)
                && obs.observed_object_cell(target).is_some()
                && obs.entity_type(rules,target).is_some_and(|ty|ty.category!=ObjectCategory::Building)
                && obs.engage(rules,id,target)==Engage::Ready && obs.can_hurt(rules,id,target));
        let leaving=|g:Goal| matches!(g,Goal::Move {cell} if cell!=unit.cell
            && (safe_leg(guns,unit.cell,cell,true)||escape_reduces(guns,unit.cell,cell))
            && valid_cell(rules,obs,unit,cell));
        let native_bad=route_bad||native.is_some_and(|g| bad(g))
            || (exposed && !native.is_some_and(|g| committed_counter(g)
                ||mobile_shot(g)||leaving(g)
                || supported_ready_fire(brain,rules,obs,unit,g)));
        if !next_bad && !native_bad { continue; }
        if next_bad && !native_bad {
            if let Some(g)=next.filter(|g|Some(*g)!=native){
                brain.tracked.discard_unsubmitted(tick,id,g);
            }
            replacements.insert(id,None);
            continue;
        }
        // A safe explicit replacement already supersedes the old pursuit;
        // Stop by itself does not get a tank out of a cannon envelope.
        if native_bad && !next_bad && next.is_some_and(|g| if exposed {
            committed_counter(g)||mobile_shot(g)||leaving(g)
                ||supported_ready_fire(brain,rules,obs,unit,g)
        } else { matches!(g,Goal::Move {..}|Goal::Attack {..}|Goal::AttackMove {..}|Goal::Stop) }) { continue; }
        // An already-idle gun with no escape post is not being saved by
        // another Stop. Still reject an unsafe proposed attack; do not
        // cancel an unrelated primary or renew its safety hold every tick.
        let idle_exposed=exposed
            && idle_without_native_action(native,obs.destination(id),unit.cell);
        // Preserve the computed route for the eventual replacement. Searching
        // a second time for the same route is expensive in large battles.
        let idle_escape=idle_exposed.then(|| {
            let rear=brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell);
            brain.safety.escape_post(rules,obs,unit,guns,rear,shooting(rules,obs,id))
        });
        if idle_escape.is_some_and(|escape|
            futile_idle_stop(native,obs.destination(id),unit.cell,escape)) {
            if let Some(g)=next.filter(|_|next_bad) {
                brain.tracked.discard_unsubmitted(tick,id,g);
            }
            if next.is_some() {replacements.insert(id,None);}
            brain.safety.idle_front_no_exit=brain.safety.idle_front_no_exit.saturating_add(1);
            continue;
        }
        if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==super::tasks::JobKind::Counter) {
            if let Some(target)=job.target {
                brain.specialist_risk_after.insert((id,target),tick.saturating_add(150));
            }
            brain.tracked.cancel_for_safety(id);
        } else if brain.census.main_available(unit) { brain.tracked.cancel_for_safety(id); }
        else { brain.tracked.forget_primary(id); }
        let replacement=if !native_bad { None } else if covered(guns,unit.cell) {
            let escape=idle_escape.unwrap_or_else(||{
                brain.safety.escape_post(rules,obs,unit,guns,
                    brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell),
                    shooting(rules,obs,id))
            });
            escape.map(|cell| Goal::Move {cell}).or(Some(Goal::Stop))
        } else { Some(Goal::Stop) };
        if brain.safety.blocked_at.get(&id).is_none_or(|at| tick.saturating_sub(*at)>=ABORT_FRAMES) {
            brain.safety.blocked_at.insert(id,tick);
            log::info!("auto play: front_guard_veto tick={tick} actor={id} infantry={} released={} proposed={next:?} native={native:?}",unit.slot==Slot::Infantry,released.is_some());
        }
        let replacement=replacement.filter(|g| Some(*g)!=native
            && safety_request_due(brain.safety.requested.get(&id),*g,tick));
        if let Some(goal)=replacement { brain.safety.requested.insert(id,(goal,tick)); }
        replacements.insert(id,replacement);
    }
}

/// A focus-rotation lease withdraws only the chosen actor. The native repair
/// owner and the player's controls retain priority. Continue a real outward
/// destination instead of rewriting it every frame; never cross a new gun.
fn review_rotations(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    replacements:&mut BTreeMap<u64,Option<Goal>>) {
    if brain.charge_rotating.is_empty() {return;}
    let tick=obs.tick();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let rotating:Vec<_>=brain.census.units.iter().filter(|u|u.controllable() && !u.in_service()
        && !obs.own_repair_service(rules,u.entity_id)
        && brain.charge_rotating.get(&u.entity_id).is_some_and(|(_,until)|tick<*until))
        .copied().collect();
    for unit in &rotating {
        let id=unit.entity_id;
        if replacements.contains_key(&id) || brain.tracked.tasks.get(id).is_some() {continue;}
        brain.tracked.forget_primary(id);
        let guns=envelopes(rules,obs,id,&visible,false);
        let native=native_goal(obs,unit);
        let exposed=covered(&guns,unit.cell);
        let leaving=matches!(native,Some(Goal::Move {cell}) if cell!=unit.cell
            && valid_cell(rules,obs,unit,cell)
            && (safe_leg(&guns,unit.cell,cell,true)||escape_reduces(&guns,unit.cell,cell)));
        let rear=brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell);
        let goal=if leaving {None}
            else if exposed {
                retreat_step(rules,obs,unit,&guns,rear,shooting(rules,obs,id))
                    .or_else(||front_escape_step(rules,obs,unit,&guns,rear,shooting(rules,obs,id)))
                    .map(|cell|Goal::Move {cell}).or(Some(Goal::Stop))
            } else if matches!(native,Some(Goal::Attack {..}|Goal::AttackMove {..})) {Some(Goal::Stop)}
            else {None};
        let goal=goal.filter(|g|Some(*g)!=native && brain.safety.requested.get(&id)
            .is_none_or(|(last,at)|last!=g||tick.saturating_sub(*at)>=RETRY_FRAMES));
        if let Some(g)=goal {
            brain.safety.requested.insert(id,(g,tick));
            log::info!("auto play: v56_rotation_order tick={tick} actor={id} goal={g:?}");
        }
        // Never let a same-frame ordinary pursuit undo the withdrawal. This
        // does not alter the other vehicles' existing attack orders.
        replacements.insert(id,goal);
    }
}

/// Check both new winners and native missions that have been allowed to run
/// without a new order. This closes the Attack and Capture handoff holes.
fn isolated_overmatched(own:i32,enemy:i32,attackers:usize,allies:usize)->bool {
    allies==0 && attackers>=2 && i64::from(enemy)*2>=i64::from(own.max(1))*3
}

fn unreachable_attack(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,goal:Goal)->bool {
    match goal {
        Goal::AttackMove{cell}=>!super::orders::reachable(rules,obs,u.entity_id,cell),
        Goal::Attack{target}=>{
            let Some(cell)=obs.observed_object_cell(target) else {return false;};
            if !obs.is_hostile(target) || obs.engage(rules,u.entity_id,target)==Engage::Ready {return false;}
            if obs.entity_type(rules,target).is_some_and(|ty|ty.category==ObjectCategory::Building) {
                !obs.object_type(rules,u.type_id).is_some_and(|ty|
                    super::orders::building_perimeter_reachable(
                        rules,obs,ty.movement_zone,u.cell,target))
            } else {!super::orders::reachable(rules,obs,u.entity_id,cell)}
        }
        _=>false,
    }
}

/// Local force continuity: a remote army cannot protect a lone vehicle.
fn review_isolated(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    proposed:&BTreeMap<u64,Goal>,replacements:&mut BTreeMap<u64,Option<Goal>>,
    ready_counters:&BTreeMap<u64,BTreeSet<u64>>,standoff:&BTreeSet<(u64,u64)>) {
    let tick=obs.tick();
    // Keep the final check bounded; unreachable new orders are checked every
    // frame, mobile threat comparisons on the ordinary short cadence.
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let units:Vec<_>=brain.census.units.iter().filter(|u|
        u.controllable() && u.traits.combat && !u.traits.engineer
        && !u.in_service() && ground_recovery_unit(rules,obs,u)
        && !replacements.contains_key(&u.entity_id)
        && !super::advance::siege_member(brain,tick,u.entity_id)
        && !obs.own_repair_service(rules,u.entity_id)
        && !super::orders::committed_garrison_entry(&brain.tracked,rules,obs,u.entity_id)
    ).cloned().collect();
    for unit in &units {
        let id=unit.entity_id;
        let next=proposed.get(&id).copied();
        let native=native_goal(obs,unit);
        let attack=|g:Goal|matches!(g,Goal::Attack{..}|Goal::AttackMove{..});
        let losing=|g:Goal|matches!(g,Goal::Attack{target}
            if !standoff.contains(&(id,target))
                && !ready_counters.get(&target).is_some_and(|ids|ids.contains(&id))
                && obs.observed_object_cell(target).is_some()
                && !super::super_ops::protected_commitment(brain,obs,id,target)
                && tactics::unfavourable_direct_trade(rules,obs,id,target)
                && !tactics::supported_direct_trade(&brain.census,rules,obs,id,target,unit.cell)
                && !tactics::finish_window(rules,obs,id,target,unit.cell,&visible));
        let next_duel=next.is_some_and(losing);
        let native_duel=(tick%15==id%15 || next_duel) && native.is_some_and(losing);
        let next_bad=next_duel || next.is_some_and(|g|unreachable_attack(rules,obs,unit,g));
        let native_bad=native_duel || native.is_some_and(|g|unreachable_attack(rules,obs,unit,g));
        // A new sound order may replace a bad native pursuit. A bad new
        // duel alone must not trigger extraction from an otherwise good job.
        if native_bad && next.is_some_and(|g|!unreachable_attack(rules,obs,unit,g))
            && !next_duel {continue;}
        let mut overmatched=native_duel && native.is_some_and(|g|matches!(g,Goal::Attack{target}
            if obs.observed_object_cell(target).is_some_and(|at|
                distance(at,unit.cell)<=tactics::actual_threat_reach(rules,obs,target,id)+2)));
        let protected=matches!(next.or(native),Some(Goal::Attack{target})
            if super::super_ops::protected_commitment(brain,obs,id,target));
        if !protected&&tick%15==id%15&&next.or(native).is_some_and(attack) {
            let threats:Vec<_>=visible.iter().filter(|e|
                obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category!=ObjectCategory::Building)
                && obs.can_hurt(rules,e.entity_id,id)
                && {let reach=tactics::actual_threat_reach(rules,obs,e.entity_id,id);
                    reach>0 && distance(e.cell,unit.cell)<=reach+2}
            ).collect();
            if threats.len()>=2 {
                let allies=units.iter().filter(|ally|ally.entity_id!=id && ally.health_permille>=500
                    && distance(ally.cell,unit.cell)<=8
                    && super::orders::reachable(rules,obs,ally.entity_id,unit.cell)
                    && threats.iter().any(|e|obs.can_hurt(rules,ally.entity_id,e.entity_id))).count();
                let hostile=threats.iter().filter_map(|e|obs.object_type(rules,e.type_id))
                    .map(|ty|ty.strength.max(1)).fold(0i32,i32::saturating_add);
                let own=obs.object_type(rules,unit.type_id).map_or(1,|ty|ty.strength.max(1));
                overmatched|=isolated_overmatched(own,hostile,threats.len(),allies);
            }
        }
        if !next_bad && !native_bad && !overmatched {continue;}
        if next_bad && !native_bad && !overmatched {
            if let Some(g)=next.filter(|g|Some(*g)!=native){
                brain.tracked.discard_unsubmitted(tick,id,g);
            }
            replacements.insert(id,None);
            continue;
        }
        clear_task(brain,id);
        brain.tracked.hold(id,tick.saturating_add(90));
        brain.avoid_retreat_until.insert(id,tick.saturating_add(90));
        let guns=envelopes(rules,obs,id,&visible,true);
        let rear=brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell);
        let replacement=if overmatched {
            brain.safety.escape_post(rules,obs,unit,&guns,rear,shooting(rules,obs,id))
                .map(|cell|Goal::Move{cell}).or(Some(Goal::Stop))
        } else if native_bad {Some(Goal::Stop)} else {None};
        if brain.safety.blocked_at.get(&id).is_none_or(|at|tick.saturating_sub(*at)>=90) {
            brain.safety.blocked_at.insert(id,tick);
            log::info!("auto play: v57_local_veto tick={tick} actor={id} unreachable={} isolated={overmatched}",next_bad||native_bad);
        }
        replacements.insert(id,replacement.filter(|g|Some(*g)!=native
            && safety_request_due(brain.safety.requested.get(&id),*g,tick)));
        if let Some(Some(goal))=replacements.get(&id) {brain.safety.requested.insert(id,(*goal,tick));}
    }
}

/// Native automatic targeting can acquire a new AA-covered target after
/// admission. Reconcile the actual mission too. Stop clears the native
/// target; the aircraft idle/return path, not a synthetic landing click,
/// owns fixed-wing docking. Do not touch an existing Enter/reload.
/// Measure the native aircraft workload before planning. No extra
/// flight simulator, and no inference that expended ammo actually hit.
pub(super) fn observe_air_work(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    if brain.safety.air_sample_at.is_some_and(|at|now.saturating_sub(at)<15){return;}
    if brain.safety.air_sample_at.is_some_and(|at|now.saturating_sub(at)>60){
        brain.safety.air_flights.clear();brain.safety.air_idle_since=None;
        brain.safety.air_idle_types.clear();
    }
    brain.safety.air_sample_at=Some(now);
    // Read only current native attacks; no work credit for L3 proposals.
    let mobile:Vec<_>=if obs.forces_enabled(){
        brain.census.units.iter().filter(|u|
            super::siege_counter::mobile_air_available(brain,rules,obs,u)).copied().collect()
    }else{Vec::new()};
    let live:BTreeSet<_>=mobile.iter().map(|u|u.entity_id).collect();
    brain.safety.mobile_air_work.retain(&live,now);
    for u in mobile{
        let id=u.entity_id;
        let target=if u.mission.known()==Some(MissionType::Attack){
            obs.attack_target(id).filter(|t|obs.visible_enemy_contains(*t)&&obs.is_hostile(*t))
                .and_then(|t|obs.observed_object_cell(t).map(|at|(t,at)))
        }else{None};
        if let Some(stalled)=brain.safety.mobile_air_work.sample(now,id,u.cell,target,
            obs.own_rearm_start(id),obs.own_ammo(id)){
            brain.tracked.retire_primary(id,Goal::Attack{target:stalled});
            log::info!("auto play: ap007_mobile_air_stall tick={now} actor={id} target={stalled}");
        }
    }
    let mut current=BTreeMap::new();
    let mut unused=0usize;
    let mut counts=BTreeMap::<crate::sim::intern::InternedId,(usize,usize)>::new();
    for u in brain.census.units.iter().filter(|u|
        u.controllable()&&u.traits.combat&&super::siege_counter::fixed_wing_actor(rules,obs,u.entity_id)){
        let id=u.entity_id;
        let Some(ammo)=obs.own_ammo(id)else{continue;};
        let target=if u.mission.known()==Some(MissionType::Enter){None}
            else{obs.attack_target(id).filter(|t|obs.visible_enemy_contains(*t)
                &&obs.can_hurt(rules,id,*t))};
        let at=target.and_then(|t|obs.observed_object_cell(t));
        let distance_to=at.map_or(i32::MAX,|p|distance(u.cell,p));
        let old=brain.safety.air_flights.get(&id).copied();
        let mut sample=AirFlight{target,best:distance_to,progress:now,ammo,failed:false};
        if let Some(old)=old{
            if ammo>=0&&old.ammo>=0&&ammo<old.ammo{
                brain.safety.air_last_release=Some(now);
                brain.safety.air_releases=brain.safety.air_releases
                    .saturating_add((old.ammo-ammo) as u64);
            }else if target==old.target&&target.is_some()&&distance_to>=old.best{
                sample.best=old.best;sample.progress=old.progress;sample.failed=old.failed;
            }
        }
        if let (Some(target),Some(at))=(target,at){
            if ammo>0&&!sample.failed&&now.saturating_sub(sample.progress)>=450{
                sample.failed=true;
                if brain.safety.air_target_allowed(obs,u.type_id,target,at){
                    brain.safety.air_failure(u.type_id,target,at,now);
                }
                brain.safety.air_stalls=brain.safety.air_stalls.saturating_add(1);
                log::info!("auto play: stable_u21_air_stall tick={now} actor={id} target={target}");
            }
        }
        let working=ammo>0&&!sample.failed&&target.is_some()&&now.saturating_sub(sample.progress)<450
            &&at.zip(target).is_some_and(|(p,t)|brain.safety.air_target_allowed(obs,u.type_id,t,p));
        let idle=ammo>0&&!working&&u.health_permille>=500
            &&u.mission.known()!=Some(MissionType::Enter);
        if idle{unused+=1;}
        let (stock,idle_count)=counts.entry(u.type_id).or_default();
        *stock+=1;*idle_count+=if idle{1}else{0};
        current.insert(id,sample);
    }
    brain.safety.air_flights=current;
    brain.safety.air_idle_types.retain(|ty,_|counts.get(ty).is_some_and(|(stock,idle)|
        *idle>0&&idle.saturating_mul(2)>=*stock));
    for (ty,(stock,idle)) in counts{
        if idle>0&&idle.saturating_mul(2)>=stock{
            brain.safety.air_idle_types.entry(ty).or_insert(now);
        }
    }
    brain.safety.air_failed.retain(|_,(_,at)|now.saturating_sub(*at)<450);
    if unused==0||unused.saturating_mul(2)<brain.safety.air_flights.len(){
        brain.safety.air_idle_since=None;
    }else{brain.safety.air_idle_since.get_or_insert(now);}
    if now%600==0&&!brain.safety.air_flights.is_empty(){
        log::info!("auto play: stable_u21_air_work tick={now} aircraft={} unused_loaded={unused} releases={} stalls={}",
            brain.safety.air_flights.len(),brain.safety.air_releases,brain.safety.air_stalls);
    }
}

pub(super) fn refresh_air_batteries(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    if brain.safety.air_intel_at.is_some_and(|at|now.saturating_sub(at)<30){return;}
    brain.safety.air_intel_at=Some(now);
    // A visible empty/nonhostile location clears the previous report.
    // In fog it remains a historical danger, not a claim about current HP.
    brain.safety.air_batteries.retain(|_,e|!obs.is_cell_visible(e.cell.0,e.cell.1));
    for e in obs.visible_enemy_entities() {
        if obs.object_type(rules,e.type_id).is_some_and(|ty|
            super::siege_counter::fixed_aa_type(rules,ty)) {
            brain.safety.air_batteries.insert(e.entity_id,e);
        }
    }
}

/// Bounded fallback for a refused sortie: select a valuable, actually
/// vulnerable, visible target, not just a different object in the same
/// defended region. Engineer prizes keep the normal ceasefire policy.
fn safe_air_alternative(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,guns:&[Envelope],proposed:&BTreeMap<u64,Goal>)->Option<u64> {
    if covered(guns,u.cell) || u.health_permille<600 || obs.out_of_ammo(u.entity_id)
        || brain.director.recovering_under_fire() || brain.mobilization.active() {
        return None;
    }
    let mut candidates:Vec<_>=obs.visible_enemy_entities()
        .filter(|e|!obs.visible_enemy_invulnerable(e.entity_id)
            &&brain.safety.air_target_allowed(obs,u.type_id,e.entity_id,e.cell)
            &&brain.safety.mobile_air_allowed(u.entity_id,e.entity_id,obs.tick())
            &&!super::advanced::protect_controlled_friend(brain,rules,obs,u.entity_id,e.entity_id)
            &&!brain.safety.air_attempt_stalled(u.entity_id,e.entity_id))
        .filter_map(|e|{
            let ty=obs.object_type(rules,e.type_id)?;
            // Actual economic/production targets are preferred over
            // harmless incidental infantry when both are safe to strike.
            let valuable=ty.resource_gatherer || ty.resource_destination
                || ty.factory_type().is_some() || ty.power>0;
            Some((!valuable,distance(e.cell,u.cell),e.entity_id,e))
        }).collect();
    candidates.sort_by_key(|(low,d,id,_)|(*low,*d,*id));
    let mut committed=BTreeMap::<u64,usize>::new();
    for other in brain.census.units.iter().filter(|other|
        other.entity_id!=u.entity_id&&other.slot==Slot::Aircraft&&other.controllable()){
        let native=obs.attack_target(other.entity_id);
        let proposal=match proposed.get(&other.entity_id){
            Some(Goal::Attack{target})=>Some(*target),_=>None};
        if let Some(id)=native{*committed.entry(id).or_default()+=1;}
        if let Some(id)=proposal.filter(|id|Some(*id)!=native){
            *committed.entry(id).or_default()+=1;
        }
    }
    let head=candidates.len().min(16);
    let tail=candidates.len()-head;
    if tail>0{candidates[head..].rotate_left(((obs.tick()/15) as usize)%tail);}
    candidates.into_iter().take(24).filter_map(|(low,d,id,e)|{
        if !(super::siege_counter::air_contact_safe(rules,obs,u.entity_id,id,u.cell,e.cell,guns)
            || super::siege_counter::air_sortie_safe(rules,obs,u.entity_id,u.cell,e.cell,guns))
            || !orders::admits(rules,obs,u.entity_id,&Goal::Attack{target:id})
            || orders::reclamation_reserved(rules,obs,&brain.census,&brain.tracked,e)
        {return None;}
        let assigned=committed.get(&id).copied().unwrap_or(0);
        let shots=tactics::shots_to_finish(rules,obs,u.entity_id,id);
        Some((assigned>0,low,shots,d,id))
    }).min().map(|(_,_,_,_,id)|id)
}

/// Shared observed/remembered AA for the actual sortie planner and arbiter.
pub(super) fn sortie_envelopes(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    actor:u64)->Vec<Envelope> {
    let mut guns=super::siege_counter::air_envelopes(rules,obs,actor);
    guns.extend(super::siege_counter::remembered_air_envelopes(rules,obs,actor,
        brain.safety.air_batteries.values().copied()));
    guns
}

fn review_air_strikes(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    proposed:&BTreeMap<u64,Goal>,replacements:&mut BTreeMap<u64,Option<Goal>>) {
    refresh_air_batteries(brain,rules,obs);
    let now=obs.tick();
    for u in brain.census.units.iter().filter(|u|u.controllable() && u.traits.combat
        && !u.in_service() && !u.traits.spawned
        && super::siege_counter::combat_air_actor(rules,obs,u.entity_id)) {
        let id=u.entity_id;
        let counter=brain.tracked.tasks.get(id).filter(|j|j.kind==super::tasks::JobKind::Counter);
        if replacements.contains_key(&id)
            || brain.tracked.tasks.get(id).is_some_and(|j|j.kind!=super::tasks::JobKind::Counter)
            || brain.specialist_shuttles.contains_key(&id)
            || obs.own_factory_handoff(rules,id).is_some() {continue;}
        let next=proposed.get(&id).copied();
        let native=native_goal(obs,u);
        let native_target=obs.attack_target(id);
        if next.is_none() && native.is_none() && native_target.is_none(){continue;}
        let fixed=super::siege_counter::fixed_wing_actor(rules,obs,id);
        if fixed&&u.mission.known()==Some(MissionType::Enter)
            &&obs.own_air_sortie_dock(rules,id).is_some_and(|(dock,_)|
                obs.own_destination_object(id)==Some(dock)){
            if next.is_some_and(|g|matches!(g,Goal::Attack{..}|Goal::AttackMove{..}|Goal::GuardAt{..}|Goal::Guard|Goal::Stop)){
                replacements.insert(id,None);
            }
            continue;
        }
        // Native ongoing sorties are reviewed on a short staggered cadence;
        // every new proposal still receives an immediate safety review.
        if fixed && next.is_none() && now%5!=id%5 {continue;}
        let guns=sortie_envelopes(brain,rules,obs,id);
        let bad=|g:Goal| match g {
            Goal::Attack{target}=>!obs.is_hostile(target)
                ||!obs.visible_enemy_contains(target)||obs.visible_enemy_invulnerable(target)
                ||(counter.is_none()&&!brain.safety.mobile_air_allowed(id,target,now))
                || obs.observed_object_cell(target).is_none_or(|at|
                    (fixed&&!brain.safety.air_target_allowed(obs,u.type_id,target,at))
                    ||!(super::siege_counter::air_contact_safe(rules,obs,id,target,u.cell,at,&guns)
                        || super::siege_counter::air_sortie_safe(rules,obs,id,u.cell,at,&guns))),
            Goal::AttackMove{cell}|Goal::AttackCell{cell}|Goal::GuardAt{cell}=>
                !super::siege_counter::air_sortie_safe(rules,obs,id,u.cell,cell,&guns),
            Goal::Move{cell}=>!safe_leg(&guns,u.cell,cell,true),
            Goal::MoveToObject{target}=>obs.observed_object_cell(target)
                .is_none_or(|at|!safe_leg(&guns,u.cell,at,true)),
            _=>false
        };
        if fixed && obs.out_of_ammo(id) {
            if next.is_some_and(|g|matches!(g,Goal::Attack{..}|Goal::AttackMove{..}|Goal::GuardAt{..})) {
                replacements.insert(id,None);
            }
            continue;
        }
        if fixed && native_target.is_some_and(|target|!bad(Goal::Attack{target})
            &&!brain.safety.air_attempt_stalled(id,target))
            && next.is_some_and(|g|matches!(g,Goal::AttackMove{..}|Goal::GuardAt{..}|Goal::Guard|Goal::Stop))
        {
            // A valid sortie must not be replaced by a ground posture.
            // Explicit escape Move/Enter and superweapon dodge remain.
            replacements.insert(id,None);
            continue;
        }
        let next_bad=next.is_some_and(bad);
        // Native automatic acquisition can occur without an Outbox order.
        // Empty aircraft and an ongoing Enter belong to native reload/return.
        let native_bad=!obs.out_of_ammo(id) && (
            native_target.is_some_and(|target|bad(Goal::Attack{target})
                ||fixed&&brain.safety.air_attempt_stalled(id,target))
            || native.is_some_and(bad));
        if !next_bad && !native_bad {continue;}
        if native_bad && next.is_some_and(|g|!bad(g)
            && matches!(g,Goal::Attack{..}|Goal::Move{..}|Goal::Enter{..}))
        {continue;}
        // A new bad proposal does not invalidate a safe actual engagement.
        if !native_bad && native_target.is_some_and(|target|
            !bad(Goal::Attack{target})&&!brain.safety.air_attempt_stalled(id,target)) {
            replacements.insert(id,None);
            continue;
        }
        // Respect a real safe outward movement even if native auto-target
        // briefly sets a hostile pointer during that flight.
        if native_bad && obs.destination(id).is_some_and(|at|
            at!=u.cell && safe_leg(&guns,u.cell,at,true)
                && (!covered(&guns,u.cell) || escape_reduces(&guns,u.cell,at)))
            && u.mission.known()==Some(MissionType::Move) {
            replacements.insert(id,None);
            continue;
        }
        if native_bad {
            if fixed{
                if let Some((target,cell))=native_target.and_then(|t|
                    obs.observed_object_cell(t).map(|p|(t,p))){
                    let fresh=brain.safety.air_flights.get(&id)
                        .is_some_and(|f|f.target==Some(target)&&!f.failed);
                    let unsafe_geometry=!(super::siege_counter::air_contact_safe(
                        rules,obs,id,target,u.cell,cell,&guns)
                        ||super::siege_counter::air_sortie_safe(rules,obs,id,u.cell,cell,&guns));
                    if fresh&&unsafe_geometry{
                        if brain.safety.air_target_allowed(obs,u.type_id,target,cell){
                            brain.safety.air_failure(u.type_id,target,cell,now);
                        }
                        if let Some(f)=brain.safety.air_flights.get_mut(&id){f.failed=true;}
                    }
                }
            }
            if let Some(job)=counter {
                if let Some(target)=job.target {
                    brain.specialist_risk_after.insert((id,target),now.saturating_add(150));
                }
                brain.tracked.cancel_for_safety(id);
            }
        }
        brain.tracked.void(id,TrackedKind::Attack);
        brain.tracked.void(id,TrackedKind::AttackMove);
        brain.tracked.void(id,TrackedKind::Engage);
        brain.tracked.forget_primary(id);
        let retry=brain.safety.requested.get(&id)
            .is_none_or(|(_,at)|now.saturating_sub(*at)>=RETRY_FRAMES);
        let mut replacement=None;
        if retry {
            // No search while an exposed aircraft should be escaping.
            // Only an actually safe new target may replace the old sortie.
            if counter.is_none() && !covered(&guns,u.cell) && !obs.out_of_ammo(id)
                && (native_bad || now%15==id%15) {
                if let Some(target)=safe_air_alternative(brain,rules,obs,u,&guns,proposed) {
                    replacement=Some(Goal::Attack{target});
                    log::info!("auto play: v90_air_retarget tick={now} actor={id} old={native_target:?} target={target}");
                }
            }
            if replacement.is_none() && native_bad {
                let persistent=!fixed;
                if !persistent {
                    // A concrete native Enter to a compatible own dock is
                    // preferable to endlessly cycling Attack -> Stop -> Guard.
                    if let Some((dock,at))=obs.own_air_sortie_dock(rules,id) {
                        if safe_leg(&guns,u.cell,at,true) {
                            replacement=Some(Goal::Enter{target:dock});
                            log::info!("auto play: v90_air_return tick={now} actor={id} dock={dock} unsafe_target={native_target:?}");
                        }
                    }
                }else if covered(&guns,u.cell)
                    ||native_target.is_none_or(|target|brain.safety.mobile_air_allowed(id,target,now)){
                    let rear=brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell);
                    let exit=|at|at!=u.cell && safe_leg(&guns,u.cell,at,true)
                        && (!covered(&guns,u.cell) || escape_reduces(&guns,u.cell,at))
                        && orders::reachable(rules,obs,id,at);
                    let mut best=None;
                    for ring in [4i32,8,12,16] {
                        for (dx,dy) in [(-ring,0),(ring,0),(0,-ring),(0,ring),
                            (-ring,-ring),(-ring,ring),(ring,-ring),(ring,ring)] {
                            let (Ok(x),Ok(y))=(u16::try_from(i32::from(u.cell.0)+dx),
                                u16::try_from(i32::from(u.cell.1)+dy)) else{continue;};
                            let at=(x,y);
                            if !obs.is_cell_in_playfield(x,y) || !exit(at){continue;}
                            let rank=(exposure(&guns,at),distance(at,rear),ring,at);
                            if best.is_none_or(|old|rank<old){best=Some(rank);}
                        }
                    }
                    if let Some((_,_,_,cell))=best {replacement=Some(Goal::Move{cell});}
                }
                if replacement.is_none(){replacement=Some(Goal::Stop);}
            }
        }
        if let Some(g)=replacement {brain.safety.requested.insert(id,(g,now));}
        if brain.safety.blocked_at.get(&id).is_none_or(|at|now.saturating_sub(*at)>=ABORT_FRAMES) {
            brain.safety.blocked_at.insert(id,now);
            log::info!("auto play: v85_air_aa_veto tick={now} actor={id} proposed={next:?} native_target={native_target:?} abort={native_bad}");
        }
        replacements.insert(id,replacement);
    }
}

/// A final superweapon escape is a bounded geometric witness, not an ETA.
fn strike_exit(guns:&[Envelope],from:Cell,to:Cell)->bool{
    !covered(guns,to)&&safe_leg(guns,from,to,true)
}

const STRIKE_STALL_FRAMES:u64=120;
const STRIKE_RETRY_FRAMES:u64=120;

fn strike_progress(lease:&mut EscapeLease,from:Cell,now:u64)->bool{
    let remaining=distance(from,lease.post);
    if remaining<lease.best{
        lease.best=remaining;
        lease.last_progress=now;
    }
    remaining>0&&now.saturating_sub(lease.last_progress)<STRIKE_STALL_FRAMES
}

pub(super) fn clear_strike_leases(brain:&mut AssistBrain,now:u64){
    if !brain.safety.strike_lease.is_empty(){
        log::info!("auto play: ap020r5f_strike_clear tick={now} leases={}",brain.safety.strike_lease.len());
    }
    brain.safety.strike_lease.clear();
    brain.safety.strike_failed.clear();
    brain.safety.strike_warnings.clear();
    // Do not erase another owner's Tracked hold or restore a stale task.
    // The previous short safety hold expires through its original owner.
}

fn strike_move_post(goal:Goal)->Option<Cell>{
    match goal{
        Goal::Move{cell}=>Some(cell),
        _=>None,
    }
}

/// The existing dodge owner acts before ordinary tactics. Its late review
/// may still be followed by a restored attack. Preserve already safe exits,
/// and repair an exposed ordinary ground actor's final output if possible.
/// Never manufacture a warning or query a hidden enemy targeting decision.
pub(super) fn review_strike_escape(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox,
    strikes:&[crate::sim::control::observation::ObservedStrike]){
    if !obs.forces_enabled()||strikes.is_empty()||!obs.has_zone_grid(){
        clear_strike_leases(brain,obs.tick());
        return;
    }
    let guns:Vec<_>=strikes.iter().map(|s|
        Envelope{at:s.cell,reach:s.radius.saturating_add(1)}).collect();
    let proposed:BTreeMap<_,_>=out.orders.iter().map(|o|(o.actor,o.goal)).collect();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut replacements=BTreeMap::new();
    let mut reserved=BTreeSet::new();
    let now=obs.tick();
    // Local copies let the geometric review borrow the one safety director
    // immutably while recording this frame's lease updates.
    let mut leases=std::mem::take(&mut brain.safety.strike_lease);
    let mut failed=std::mem::take(&mut brain.safety.strike_failed);
    if brain.safety.strike_warnings.as_slice()!=strikes{
        failed.clear();
        brain.safety.strike_warnings=strikes.to_vec();
    }
    let mut active=BTreeSet::new();
    // Stable roster ordering and distinct escape posts help avoid sending
    // every tank in a cluster to the very same tile.
    for unit in &brain.census.units{
        let id=unit.entity_id;
        if !unit.controllable()||unit.in_service()||!ground_actor(rules,obs,unit)
            ||obs.owned_by_hand(id)||obs.is_deployed(id)
            ||!obs.object_type(rules,unit.type_id).is_some_and(|ty|ty.speed>0)
            ||brain.census.exclusive.contains(&id)
            ||brain.tracked.tasks.get(id).is_some()
            ||brain.joint_ops.reserves(id)
            ||brain.specialist_shuttles.contains_key(&id)
            ||brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
            ||super::super_ops::owns_strike_actor(brain,id)
            ||!covered(&guns,unit.cell){continue;}
        active.insert(id);
        let from=unit.cell;
        let hard=envelopes(rules,obs,id,&visible,false);
        let route=|post:Cell|post!=from&&safe_leg(&guns,from,post,true)
            &&brain.safety.known_control_leg(rules,obs,id,from,post,true)
            &&!covered(&hard,post)&&safe_leg(&hard,from,post,true)
            &&obs.is_cell_revealed(post.0,post.1)&&valid_cell(rules,obs,unit,post);
        let safe=|post:Cell|strike_exit(&guns,from,post)&&route(post);
        let proposed_post=proposed.get(&id).copied().and_then(strike_move_post);
        let native_post=if obs.attack_target(id).is_none()
            &&unit.mission.known()==Some(MissionType::Move){obs.destination(id)}else{None};
        // A progressing full-exit lease wins over a fresh short dodge leg.
        // New geometry may invalidate it, but mere re-ranking cannot.
        if let Some(mut lease)=leases.remove(&id){
            if safe(lease.post)&&strike_progress(&mut lease,from,now){
                reserved.insert(lease.post);
                leases.insert(id,lease);
                if proposed_post!=Some(lease.post){
                    if native_post!=Some(lease.post){
                        replacements.insert(id,Some(Goal::Move{cell:lease.post}));
                    }else if proposed.contains_key(&id){
                        // Remove the conflicting new order; the native
                        // destination is already the leased one.
                        replacements.insert(id,None);
                    }
                }
                continue;
            }
            if safe(lease.post){
                failed.insert(id,(lease.post,now.saturating_add(STRIKE_RETRY_FRAMES)));
                log::info!("auto play: ap020r5f_strike_stall tick={now} actor={id} post={:?}",lease.post);
            }else{
                // A newly unsafe destination is not a failed path: replan
                // without inheriting a ban from obsolete warning geometry.
                failed.remove(&id);
            }
        }
        let banned=failed.get(&id).copied().filter(|(_,until)|now<*until).map(|(post,_)|post);
        // A complete valid native/proposed exit can be adopted as-is.
        let existing=proposed_post.filter(|p|Some(*p)!=banned&&safe(*p))
            .or_else(||native_post.filter(|p|Some(*p)!=banned&&safe(*p)));
        if let Some(post)=existing{
            reserved.insert(post);
            leases.insert(id,EscapeLease{post,best:distance(from,post),last_progress:now});
            if native_post==Some(post)&&proposed.contains_key(&id)&&proposed_post!=Some(post){
                replacements.insert(id,None);
            }
            continue;
        }
        let mut best=None;
        // Bounded expanding cardinal/diagonal rays, with no assumption about
        // exact native path length. Prefer near exit, break ties deterministically.
        let limit=guns.iter().filter(|g|distance(g.at,from)<=g.reach)
            .map(|g|g.reach.saturating_mul(2).saturating_add(4)).max().unwrap_or(4).clamp(4,96);
        for step in 1..=limit{
            for (dx,dy) in [(1,0),(0,1),(-1,0),(0,-1),(1,1),(-1,1),(1,-1),(-1,-1)]{
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(from.0)+dx*step),
                    u16::try_from(i32::from(from.1)+dy*step))else{continue;};
                let post=(x,y);
                if Some(post)==banned||reserved.contains(&post)||!safe(post){continue;}
                best=Some(post);break;
            }
            if best.is_some(){break;}
        }
        if let Some(post)=best{
            let goal=Goal::Move{cell:post};
            reserved.insert(post);
            leases.insert(id,EscapeLease{post,best:distance(from,post),last_progress:now});
            replacements.insert(id,Some(goal));
        }else{
            // No full exit: keep a verified outward partial leg rather than
            // synthesizing Stop, or erase only an unsafe new proposal.
            if proposed_post.is_some_and(|post|route(post)){
                continue;
            }
            if proposed.contains_key(&id){replacements.insert(id,None);}
        }
    }
    let cleared=leases.keys().filter(|id|!active.contains(id)).count();
    leases.retain(|id,_|active.contains(id));
    failed.retain(|id,(_,until)|active.contains(id)&&now<*until);
    brain.safety.strike_lease=leases;
    brain.safety.strike_failed=failed;
    if cleared>0{
        log::info!("auto play: ap020r5f_strike_clear tick={now} leases={cleared}");
    }
    if replacements.is_empty(){return;}
    out.attachments.retain(|a|!replacements.contains_key(&a.actor));
    out.commands.retain(|c|!matches!(c,Command::ToggleInfantryDeploy{entity_id}
        if replacements.contains_key(entity_id)));
    out.review_retain_orders(|o|!replacements.contains_key(&o.actor));
    let mut urgent=Vec::new();
    for (actor,goal) in replacements{
        if let Some(goal)=goal{
            // A blast may resolve before the ordinary 120-frame movement
            // retry term. Still avoid sending the same refused click every tick.
            if brain.safety.requested.get(&actor).is_some_and(|(last,at)|
                *last==goal&&now.saturating_sub(*at)<15){continue;}
            clear_task(brain,actor);
            brain.safety.requested.insert(actor,(goal,now));
            brain.tracked.hold(actor,now.saturating_add(ABORT_FRAMES));
            log::info!("auto play: ap020r5a_strike_escape tick={now} actor={actor} goal={goal:?} proposed=true");
            urgent.push(Order{actor,goal});
        }
    }
    let admitted:Vec<_>=urgent.iter().map(|o|(o.actor,o.goal)).collect();
    out.review_prepend_orders(urgent);
    for (id,goal) in admitted{out.allow_disengagement(id,goal);}
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r5f_strike_progress_has_a_bound_and_new_geometry_wins(){
    let mut lease=EscapeLease{post:(30,20),best:10,last_progress:100};
    assert!(strike_progress(&mut lease,(20,20),219));
    assert!(!strike_progress(&mut lease,(20,20),220));
    assert!(strike_progress(&mut lease,(24,20),220));
    assert_eq!(lease.last_progress,220);
    let old=Envelope{at:(20,20),reach:4};
    assert!(strike_exit(&[old],(24,20),lease.post));
    let new=Envelope{at:(30,20),reach:3};
    assert!(!strike_exit(&[old,new],(24,20),lease.post));
    assert!(!strike_progress(&mut lease,(30,20),221));
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r5a_strike_exit_cannot_enter_second_blast(){
    let a=Envelope{at:(20,20),reach:4};
    let b=Envelope{at:(28,20),reach:3};
    assert!(strike_exit(&[a],(20,20),(25,20)));
    assert!(!strike_exit(&[a,b],(20,20),(25,20)));
    assert!(!strike_exit(&[a],(22,20),(14,20)));
    assert!(strike_exit(&[a,b],(20,20),(20,25)));
}

pub(super) fn review(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>, out: &mut Outbox)
    ->Option<(u64,BTreeSet<u64>)>{
    let tick = obs.tick();
    observe_controllers(brain,rules,obs);
    remember_roles(brain,tick);
    let plans = std::mem::take(&mut brain.safety.plans);
    out.attachments.retain(|a| !plans.contains_key(&a.actor));
    let proposed: BTreeMap<_,_> = out.orders.iter().map(|o| (o.actor,o.goal)).collect();
    let mut replacements = plans;
    review_rotations(brain,rules,obs,&mut replacements);
    let units: Vec<_> = brain.census.units.iter().filter(|u| u.controllable()
        && ground_actor(rules,obs,u) && !replacements.contains_key(&u.entity_id)
        && (u.traits.engineer || brain.safety.caution_until.contains_key(&u.entity_id)
            || obs.object_type(rules,u.type_id).is_some_and(|ty|ty.agent)
            || (u.traits.occupier && (u.mission.known()==Some(MissionType::Capture)
                || matches!(proposed.get(&u.entity_id),Some(Goal::Capture {..}))))))
        .cloned().collect();
    if !units.is_empty() {
        let visible: Vec<_> = obs.visible_enemy_entities().collect();
        let mut by_type = BTreeMap::new();
        for unit in &units {
            let id = unit.entity_id;
            if !unit.traits.engineer && super::advance::siege_member(brain,tick,id) { continue; }
            if obs.own_repair_service(rules,id) { continue; }
            let next = proposed.get(&id).copied();
            let garrison_entry=unit.traits.occupier && !unit.traits.engineer
                && (unit.mission.known()==Some(MissionType::Capture)
                    || matches!(next,Some(Goal::Capture {..})));
            let agent=obs.object_type(rules,unit.type_id).is_some_and(|ty|ty.agent);
            let all_weapons=unit.traits.engineer || garrison_entry || agent;
            // Two spies of the same type may wear different uniforms.
            let guns=by_type.entry((unit.type_id,all_weapons,agent.then_some(id)))
                .or_insert_with(||envelopes(rules,obs,id,&visible,all_weapons));
            let job=brain.tracked.tasks.get(id);
            let actual_capture=native_capture_target(obs,unit);
            let native=native_goal(obs,unit);
            let capture_path=matches!(native,Some(Goal::Capture{..}))
                &&!agent&&(unit.traits.engineer||garrison_entry);
            let capture_risk=(!agent&&(unit.traits.engineer||garrison_entry)
                &&(capture_path||matches!(next,Some(Goal::Capture{..})))).then(||{
                let mut risk=CaptureRisk::read(rules,obs,id,unit.cell,&visible);
                if !tactics::psychic_immune(rules,obs,id){
                    risk.hard.extend(brain.safety.control_guns.iter().map(|(_,g)|*g));
                }
                risk
            });
            let capture_valid=|g:Goal,continuing:bool| {
                let Goal::Capture{target}=g else{return false;};
                if !unit.traits.engineer && !garrison_entry && !agent {return false;}
                let remembered=if continuing && actual_capture==Some(target) {
                    job.filter(|j|j.target==Some(target)).and_then(|j|j.cell)
                } else {None};
                if (agent||unit.traits.engineer)&&obs.observed_object_cell(target).or(remembered)
                    .is_some_and(|p|!brain.safety.specialist_route(agent,unit.cell,p)){
                    return false;
                }
                if agent {
                    return orders::spy_capture_route_safe(rules,obs,id,unit.cell,target,remembered,guns);
                }
                if obs.observed_object_cell(target).is_some() && unit.traits.engineer
                    && (!obs.can_take_building(rules,id,target)
                        || !super::site_risk::capture_site_safe(&brain.census,rules,obs,target,&visible))
                {return false;}
                capture_approach(rules,obs,id,target,unit.traits.engineer,&visible,remembered,capture_risk.as_ref())
            };
            let safe_next_capture=next.is_some_and(|g|capture_valid(g,false));
            let safe_native_capture=native.is_some_and(|g|capture_valid(g,true));
            let unsafe_order=|g:Goal,continuing:bool| {
                if matches!(g,Goal::Capture{..}) && (unit.traits.engineer || garrison_entry || agent) {
                    !(if continuing {safe_native_capture} else {safe_next_capture})
                } else {
                    let learned=if agent||unit.traits.engineer{
                        match g{
                            Goal::Move{cell}|Goal::AttackMove{cell}|Goal::GuardAt{cell}=>Some(cell),
                            Goal::MoveToObject{target}=>obs.observed_object_cell(target),
                            _=>None,
                        }.is_some_and(|cell|!brain.safety.specialist_route(agent,unit.cell,cell))
                    }else{false};
                    if let Goal::Move{cell}=g{
                        if unit.traits.engineer&&!agent
                            &&brain.specialist_waypoints.get(&id).is_some_and(|(_,post,_,_,_)|*post==cell)
                        {
                            return learned||!capture_leg_safe(rules,obs,id,unit.cell,cell,&visible)
                                ||!valid_cell(rules,obs,unit,cell);
                        }
                    }
                    learned||unsafe_goal(rules,obs,unit,guns,g)
                }
            };
            // The accepted target can remain safe while an actual path
            // detours through fire. Preserve the spy's actor-specific
            // policy instead of replacing it with ordinary tank geometry.
            let route_bad=if native.is_some() && (capture_path||!guns.is_empty()) {
                let route=obs.own_route_prefix(id);
                if capture_path {
                    capture_risk.as_ref().is_none_or(|risk|!risk.route_prefix(unit.cell,&route))
                }else if agent{
                    let mut from=unit.cell;
                    route.into_iter().any(|to|{
                        let bad=from!=to&&!orders::spy_leg_safe(guns,from,to,true);
                        from=to;bad
                    })
                }else{!route_prefix_safe(guns,unit.cell,&route,true)}
            }else{false};
            let next_bad=next.is_some_and(|g|unsafe_order(g,false)||(route_bad&&Some(g)==native));
            let native_bad=route_bad||native.is_some_and(|g|unsafe_order(g,true))
                || (matches!(unit.mission.known(),Some(MissionType::AttackMove|MissionType::Guard|MissionType::AreaGuard))
                    && obs.attack_target(id).is_some_and(|target|unsafe_goal(rules,obs,unit,guns,Goal::Attack{target})));
            // The old square exposure check must not undo a Capture which
            // the shared, actor-specific route policy has already accepted.
            // Other combat/retreat orders still use the original envelopes.
            let leg=|at,escape|if agent {orders::spy_leg_safe(guns,unit.cell,at,escape)}
                else{safe_leg(guns,unit.cell,at,escape)};
            let waypoint=brain.specialist_waypoints.get(&id).map(|(_,post,_,_,_)|*post);
            let safe_waypoint=unit.traits.engineer&&!agent&&waypoint.is_some_and(|post|
                (next==Some(Goal::Move{cell:post})&&!next_bad)
                ||(native==Some(Goal::Move{cell:post})&&!native_bad));
            let exposed=!leg(unit.cell,false)
                &&!(safe_native_capture&&!route_bad)&&!(safe_next_capture&&!next_bad)&&!safe_waypoint;
            if next_bad&&!native_bad&&!exposed {
                // Preserve the observed native job. Drop only the rejected
                // proposal's resumable primary; never abandon a safe walk.
                if let Some(g)=next.filter(|g|Some(*g)!=native){
                    brain.tracked.discard_unsubmitted(tick,id,g);
                    if let Goal::Capture{target}=g{
                        if unit.traits.engineer{
                            brain.asset_ops.settle_proposal(tick,id,target,false);
                        }
                    }
                    if let Goal::Move{cell}=g{
                        if brain.specialist_waypoints.get(&id).is_some_and(|(_,p,_,_,_)|*p==cell){
                            brain.specialist_waypoints.remove(&id);
                        }
                    }
                }
                replacements.insert(id,None);
                continue;
            }
            // A new safe movement out of fire supersedes a bad old order.
            let safe_exit = next.is_some_and(|g| matches!(g,Goal::Move {cell}
                if cell != unit.cell && leg(cell,true) && valid_cell(rules,obs,unit,cell)
                    && (!(agent||unit.traits.engineer)||!next_bad
                        ||brain.safety.specialist_returning(id)&&exposed)
                    && (!shooting(rules,obs,id) || distance(unit.cell,cell)<=2)));
            let native_exit = native.is_some_and(|g| matches!(g,Goal::Move {cell}
                if cell != unit.cell && leg(cell,true))) && !native_bad;
            // A safe, explicit replacement is allowed to cancel an unsafe
            // native pursuit. Do not veto the very retarget that saves it.
            let overrides = !exposed && next.is_some_and(|g| !next_bad && match g {
                Goal::Move {cell} | Goal::AttackMove {cell} => !shooting(rules,obs,id) || distance(unit.cell,cell)<=2,
                Goal::Attack {..} | Goal::Capture {..} | Goal::Enter {..} | Goal::Stop => true,
                _ => false,
            });
            if safe_exit || overrides || (!next_bad && !native_bad && (!exposed || native_exit)) { continue; }
            let rear = brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell);
            let idle_exposed=exposed && !native_bad
                && (unit.traits.engineer||agent||garrison_entry)
                && obs.own_destination_object(id).is_none()
                && idle_without_native_action(native,obs.destination(id),unit.cell);
            // Compute escape at most once. An idle actor trapped in the same
            // envelope must not receive Stop/hold every safety review.
            let idle_escape=idle_exposed.then(||
                brain.safety.escape_post(rules,obs,unit,guns,rear,shooting(rules,obs,id)));
            if idle_escape.is_some_and(|escape|escape.is_none()) {
                if let Some(g)=next {
                    brain.tracked.discard_unsubmitted(tick,id,g);
                    if let Goal::Capture{target}=g {
                        if unit.traits.engineer {
                            brain.asset_ops.settle_proposal(tick,id,target,false);
                        }
                    }
                    if let Goal::Move{cell}=g {
                        if brain.specialist_waypoints.get(&id).is_some_and(|(_,post,_,_,_)|*post==cell) {
                            brain.specialist_waypoints.remove(&id);
                        }
                    }
                }
                // Keep genuine existing recovery/abandonment bookkeeping.
                // Block new unsafe proposals and attachments without inventing
                // a fresh native Stop or extending the actor's safety hold.
                replacements.insert(id,None);
                brain.safety.idle_specialist_no_exit=
                    brain.safety.idle_specialist_no_exit.saturating_add(1);
                continue;
            }
            let bad_target = native.filter(|_|native_bad).or(next.filter(|_|next_bad));
            if let Some(Goal::Capture {target}) = bad_target {
                brain.specialist_risk_after.insert((id,target),tick.saturating_add(240));
                if unit.traits.engineer {brain.asset_ops.aborted(tick,id,target);}
            }
            if (unit.traits.engineer||agent)&&(native_bad||exposed){
                let to=match bad_target{
                    Some(Goal::Capture{target})=>obs.observed_object_cell(target),
                    Some(Goal::Move{cell}|Goal::AttackMove{cell})=>Some(cell),
                    _=>None,
                };
                if let Some(to)=to{
                    if let Some(risk)=capture_risk.as_ref().filter(|_|matches!(bad_target,Some(Goal::Capture{..}))) {
                        // Only actual intersecting hard boxes are compatible
                        // with the existing persistent route-memory geometry.
                        // A mobile circular near miss or invalid target must
                        // not be learned as a permanent square obstruction.
                        if !safe_leg(&risk.hard,unit.cell,to,false){
                            brain.safety.remember_veto(false,unit.cell,to,&risk.hard,tick);
                        }
                    }else if !safe_leg(guns,unit.cell,to,false){
                        brain.safety.remember_veto(agent,unit.cell,to,guns,tick);
                    }
                }
                brain.safety.abandon(id);
            }
            let ended=brain.tracked.tasks.get(id).filter(|job|
                job.kind==super::tasks::JobKind::Engineer&&job.target.is_some_and(|target|
                    bad_target==Some(Goal::Capture{target}))).map(|job|super::tasks::JobEnd{
                actor:id,job,reason:super::tasks::EndReason::SafetyBlocked});
            if let Some(end)=ended{
                log::info!("auto play: ap020_capture_end tick={tick} actor={id} target={:?} reason=safety native_bad={native_bad} route_bad={route_bad} exposed={exposed}",end.job.target);
            }
            clear_task(brain,id);
            if let Some(end)=ended{brain.finish_specialist_job(tick,end);}
            brain.tracked.hold(id,tick.saturating_add(ABORT_FRAMES));
            if !unit.traits.engineer {
                brain.avoid_retreat_until.insert(id,tick.saturating_add(ABORT_FRAMES));
            }
            let replacement = if native_exit { None } else if exposed {
                idle_escape.unwrap_or_else(||
                    brain.safety.escape_post(rules,obs,unit,guns,rear,shooting(rules,obs,id)))
                    .map(|cell| Goal::Move {cell}).or(Some(Goal::Stop))
            } else if native_bad { Some(Goal::Stop) }
            else { None }; // a safe existing detour is still valid
            let replacement = replacement.filter(|g| Some(*g)!=native);
            let report = brain.safety.blocked_at.get(&id).is_none_or(|at| tick.saturating_sub(*at)>=ABORT_FRAMES);
            if report {
                if unit.traits.engineer && (matches!(native,Some(Goal::Capture{..}))
                    ||matches!(next,Some(Goal::Capture{..}))) {
                    log::info!("auto play: ap020_capture_review tick={tick} actor={id} native={native:?} proposed={next:?} native_capture_safe={safe_native_capture} proposed_capture_safe={safe_next_capture} route_bad={route_bad} exposed={exposed}");
                }
                if unit.traits.engineer && super::trace_enabled("AUTOPLAY_V56_TRACE") {
                    let reason=match bad_target {
                        Some(Goal::Capture {target})=>match obs.observed_object_cell(target) {
                            None=>"target-not-observed",
                            Some(_) if !obs.can_take_building(rules,id,target)=>"native-capture-ineligible",
                            Some(cell) if !safe_leg(guns,unit.cell,cell,false)=>"route-envelope",
                            Some(_) if !super::site_risk::capture_site_safe(&brain.census,rules,obs,target,&visible)=>"site-pressure",
                            _=>"other-capture",
                        },
                        _=>"other-goal-or-exposed",
                    };
                    log::info!("auto play: v56_engineer_veto tick={tick} actor={id} reason={reason} target={bad_target:?}");
                }
                brain.safety.blocked_at.insert(id,tick);
                log::info!("auto play: safety_veto tick={tick} actor={id} engineer={} proposed={next:?} native={native:?} replacement={replacement:?}", unit.traits.engineer);
            }
            // Avoid re-sending an unaccepted stop/escape every frame. This
            // is a request cooldown, never permission to accept an unsafe goal.
            let replacement = replacement.filter(|goal|
                safety_request_due(brain.safety.requested.get(&id),*goal,tick));
            if let Some(goal) = replacement { brain.safety.requested.insert(id,(goal,tick)); }
            replacements.insert(id,replacement);
        }
    }
    // Compute one bounded counter-fire approval from existing specialist
    // ownership, visible enemy capability and ready native weapons. Every
    // final gate reads this same decision; no second counter commander.
    let standoff=ready_standoff_attacks(brain,rules,obs,&proposed,&replacements);
    if tick%150==0&&!standoff.is_empty(){
        log::info!("auto play: p3_standoff_sample tick={tick} eligible_pairs={}",standoff.len());
    }
    let ready_counters=ready_counter_commitments(brain,rules,obs,&proposed,&replacements);
    review_air_strikes(brain,rules,obs,&proposed,&mut replacements);
    review_front(brain,rules,obs,&proposed,&mut replacements,&ready_counters,&standoff);
    review_isolated(brain,rules,obs,&proposed,&mut replacements,&ready_counters,&standoff);
    // The preliminary Counter cohort is a provisional fire estimate. A later
    // local-threat or front veto may remove a shooter; the old estimate then
    // overstates the fire available before the controller can react. Only
    // re-evaluate when a member was actually preempted, keeping normal-frame
    // work bounded for large armies.
    let surviving_counters=if counter_cohort_changed(&ready_counters,&replacements) {
        brain.safety.counter_cohort_rechecked=brain.safety.counter_cohort_rechecked.saturating_add(1);
        ready_counter_commitments(brain,rules,obs,&proposed,&replacements)
    }else{ready_counters};
    let approved=review_control_exposure(brain,rules,obs,&proposed,&mut replacements,&surviving_counters,&standoff);
    // Bind the same cohort whose forecast justified the safety decision.
    // Later reviewers may delete a member, but they may not silently
    // downgrade the remaining necessary attacks to independent requests.
    for (&target,members) in &surviving_counters{
        out.require_attack_cohort(target,members.clone());
    }
    if let Some((target,members))=&approved{
        out.require_attack_cohort(*target,members.clone());
    }
    if tick%600==0 && (brain.safety.idle_front_no_exit>0
        ||brain.safety.idle_specialist_no_exit>0
        ||brain.safety.idle_control_no_exit>0||brain.safety.counter_cohort_rechecked>0
        ||brain.safety.escape_reused>0||brain.safety.escape_stalled>0) {
        log::info!("auto play: u28_safety_noop tick={tick} idle_front_no_exit={} idle_control_no_exit={} idle_specialist_no_exit={} counter_cohort_rechecked={} escape_reused={} escape_stalled={}",
            brain.safety.idle_front_no_exit,brain.safety.idle_control_no_exit,
            brain.safety.idle_specialist_no_exit,
            brain.safety.counter_cohort_rechecked,brain.safety.escape_reused,
            brain.safety.escape_stalled);
    }
    if replacements.is_empty(){return approved;}
    out.attachments.retain(|a| !replacements.contains_key(&a.actor));
    // The ordinary deploy pass runs before us. Do not leave a contradictory
    // raw toggle on a healthy actor whose new movement was safety-vetoed.
    // Recovery's own deliberate undeploy toggle remains intact.
    out.commands.retain(|c| !matches!(c,Command::ToggleInfantryDeploy {entity_id}
        if replacements.contains_key(entity_id) && !brain.safety.wounded.contains(entity_id)));
    // One order per actor. Urgent safe replacements go first, with stable
    // actor-id ordering; the remaining winners keep their original order.
    out.review_retain_orders(|o| !replacements.contains_key(&o.actor));
    let urgent: Vec<_> = replacements.into_iter().filter_map(|(actor, goal)|
        goal.map(|goal| Order {actor,goal})).collect();
    let permitted:Vec<_>=urgent.iter().map(|order|(order.actor,order.goal)).collect();
    out.review_prepend_orders(urgent);
    for (actor,goal) in permitted {
        out.allow_disengagement(actor,goal);
    }
    approved
}

/// A later collateral/emergency filter can invalidate a joint control
/// attack. Cancel only its now-unapproved native pursuit; leave unrelated
/// accepted orders and native services untouched.
pub(super) fn stop_rejected_attack(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox,target:u64,actors:&BTreeSet<u64>){
    out.review_retain_orders(|o|!actors.contains(&o.actor)||o.goal!=(Goal::Attack{target}));
    let mut ordered:BTreeSet<_>=out.orders.iter().map(|o|o.actor).collect();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    for &id in actors{
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        if ordered.contains(&id)||!u.controllable()||u.in_service()
            ||obs.own_warp_in_progress(id)||obs.own_repair_service(rules,id)
            ||obs.attack_target(id)!=Some(target){continue;}
        let goal=if safe_attack_leg(rules,obs,&u,u.cell,&visible){Goal::Stop}
            else{local_reset_post(rules,obs,&u,&visible,brain.census.rally.unwrap_or(u.cell))
                .map(|cell|Goal::Move{cell}).unwrap_or(Goal::Stop)};
        if orders::admits(rules,obs,id,&goal){
            brain.tracked.cancel_for_safety(id);
            brain.safety.requested.insert(id,(goal,obs.tick()));
            out.review_push_order(Order{actor:id,goal});
            out.allow_disengagement(id,goal);
            ordered.insert(id);
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn ap020_p3_standoff_allows_only_outside_real_reach(){
        let target=Envelope{at:(25,20),reach:5};
        assert!(standoff_post_safe((19,20),&[],target,&[],&[]));
        assert!(!standoff_post_safe((20,20),&[],target,&[],&[]));
        assert!(!standoff_post_safe((19,20),&[(20,20)],target,&[],&[]));
    }

    #[test]
    fn ap020_p3_standoff_keeps_other_controller_and_battery_veto(){
        let target=Envelope{at:(25,20),reach:5};
        let other=Envelope{at:(12,20),reach:7};
        assert!(!standoff_post_safe((19,20),&[],target,&[other],&[]));
        assert!(!standoff_post_safe((19,20),&[],target,&[],&[other]));
        let battery=Envelope{at:(10,20),reach:4};
        assert!(standoff_post_safe((19,20),&[],target,&[],&[battery]));
        assert!(!standoff_post_safe((19,20),&[(14,20)],target,&[],&[battery]));
    }

    #[test]
    fn ap020_p3_standoff_does_not_require_a_finish_forecast(){
        let target=Envelope{at:(25,20),reach:5};
        assert!(!counter_finish_window(1000,1000,30));
        assert!(standoff_post_safe((19,20),&[],target,&[],&[]));
    }

    #[test]
    fn idle_under_a_gun_without_movement_is_not_a_new_stop_job(){
        assert!(idle_without_native_action(None,None,(20,20)));
        assert!(idle_without_native_action(None,Some((20,20)),(20,20)));
        assert!(!idle_without_native_action(Some(Goal::Attack{target:9}),None,(20,20)));
        assert!(!idle_without_native_action(None,Some((21,20)),(20,20)));
        assert!(!idle_without_native_action(Some(Goal::Move{cell:(22,20)}),None,(20,20)));
        assert!(futile_idle_stop(None,None,(20,20),None));
        assert!(!futile_idle_stop(None,None,(20,20),Some((25,20))));
        assert!(!futile_idle_stop(Some(Goal::Attack{target:9}),None,(20,20),None));
    }

    #[test]
    fn counter_fire_window_rechecks_only_after_a_member_is_vetoed(){
        let cohort=BTreeMap::from([(9,BTreeSet::from([3,4]))]);
        assert!(!counter_cohort_changed(&cohort,&BTreeMap::new()));
        assert!(!counter_cohort_changed(&cohort,
            &BTreeMap::from([(5,Some(Goal::Stop))])));
        assert!(counter_cohort_changed(&cohort,&BTreeMap::from([(4,None)])));
        assert!(counter_cohort_changed(&cohort,
            &BTreeMap::from([(3,Some(Goal::Move{cell:(1,2)}))])));
    }

    #[test]
    fn u28_counter_commitment_requires_a_ready_cohort_with_enough_damage(){
        // Two actual, attack-ready guns may form one qualifying counter;
        // an approach reservation by itself contributes no damage here.
        assert!(!counter_finish_window(100,0,90));
        assert!(!counter_finish_window(100,99_999,90));
        assert!(counter_finish_window(100,100_000,90));
        assert!(!counter_finish_window(100,100_000,45));
        assert!(counter_finish_window(100,200_000,45));
        assert!(!counter_finish_window(0,200_000,90));
    }

    #[test]
    fn u23_escape_geometry_handles_large_coordinates(){
        let guns=[Envelope{at:(0,0),reach:50_000}];
        assert!(safe_leg(&guns,(49_000,49_000),(65_000,65_000),true));
        assert!(!safe_leg(&guns,(65_000,65_000),(49_000,49_000),true));
        let large=[Envelope{at:(0,0),reach:65_000}];
        assert!(safe_leg(&large,(32_768,32_768),(65_535,65_535),true));
    }

    #[test]
    fn v62_elites_withdraw_earlier_without_becoming_hero_only_units() {
        assert_eq!(ranked_entry_floor(false,false),300);
        assert_eq!(ranked_entry_floor(false,true),550);
        assert_eq!(ranked_recovery_floor(false,true),700);
        assert!(ranked_entry_floor(true,false)>ranked_entry_floor(false,true));
    }
    #[test]
    fn isolated_guard_requires_real_local_superiority() {
        assert!(isolated_overmatched(400,800,2,0));
        assert!(!isolated_overmatched(400,800,2,1));
        assert!(!isolated_overmatched(400,800,1,0));
        assert!(!isolated_overmatched(400,500,2,0));
    }
    #[test]
    fn firing_annulus_accounts_for_minimum_range_and_diagonal_distance() {
        assert!(!within_firing_annulus((20,20),(20,20),6,12));
        assert!(within_firing_annulus((10,20),(20,20),6,12));
        assert!(!within_firing_annulus((10,10),(20,20),6,12));
        assert!(!within_firing_annulus((10,20),(20,20),13,12));
    }
    #[test]
    fn gun_box_includes_capture_endpoint_and_crossing() {
        let guns = [Envelope {at:(20,20),reach:6}];
        assert!(!safe_leg(&guns,(4,20),(20,20),false));
        assert!(!safe_leg(&guns,(4,20),(36,20),false));
        assert!(safe_leg(&guns,(4,12),(36,12),false));
    }
    #[test]
    fn ap012_native_route_turn_can_cross_a_box_when_endpoint_leg_is_clear(){
        let guns=[Envelope{at:(20,20),reach:3}];
        assert!(safe_leg(&guns,(10,10),(30,10),false));
        assert!(!route_prefix_safe(&guns,(10,10),&[(16,16),(20,20),(30,10)],false));
        assert!(route_prefix_safe(&guns,(20,20),&[(21,20),(22,20),(24,20)],true));
        assert!(!route_prefix_safe(&guns,(20,20),&[(24,20),(22,20)],true));
    }

    #[test]
    fn ap020_fixed_control_requires_observed_footprint_not_elapsed_time(){
        let m=FixedControl{gun:Envelope{at:(10,10),reach:9},foundation:(2,2),last_seen:1,needs_sensor:false};
        assert!(m.retain_contact(false,false,|p|p==(10,10)));
        assert!(m.retain_contact(false,false,|_|false));
        assert!(m.retain_contact(false,true,|_|true)); // observed, possibly dormant
        assert!(!m.retain_contact(false,false,|_|true));
        assert!(!m.retain_contact(true,false,|_|false));
        assert!(!observed_footprint((u16::MAX,10),(2,1),|_|true));
    }

    #[test]
    fn ap020_capture_prefix_uses_mobile_circle_and_keeps_hard_veto(){
        let gun=Envelope{at:(20,20),reach:5};
        let from=(24,24);
        let path=[(25,24),(26,24)];
        let mut risk=CaptureRisk{hard:Vec::new(),mobile:vec![gun],present_fire:false};
        assert!(risk.route(from,path[1]));
        assert!(risk.route_prefix(from,&path));
        assert!(!route_prefix_safe(&[gun],from,&path,false));
        assert!(!risk.route_prefix((30,20),&[(20,20),(30,20)]));
        risk.hard.push(gun);
        assert!(!risk.route_prefix(from,&path));
        risk.hard.clear();risk.present_fire=true;
        assert!(!risk.route_prefix(from,&path));
    }

    #[test]
    fn escape_is_outward_and_cannot_enter_another_box() {
        let a = Envelope {at:(20,20),reach:6};
        assert!(safe_leg(&[a],(23,20),(25,20),true));
        assert!(!safe_leg(&[a],(23,20),(10,20),true));
        assert!(!safe_leg(&[a,Envelope {at:(30,20),reach:5}],(23,20),(25,20),true));
    }
    // Flat synthetic fixture; these regressions do not require retail assets.
    fn scene() -> (crate::sim::world::Simulation, RuleSet) {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n1=ARTY\n[InfantryTypes]\n0=ENG\n1=RIFLE\n[BuildingTypes]\n0=TOWER\n1=PRIZE\n2=DEPOT\n\
             [TANK]\nStrength=100\nSpeed=5\nPrimary=Gun\nArmor=none\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [ARTY]\nStrength=100\nSpeed=5\nPrimary=LongGun\nArmor=none\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [ENG]\nStrength=100\nSpeed=5\nEngineer=yes\nArmor=none\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [RIFLE]\nStrength=100\nSpeed=5\nPrimary=Gun\nArmor=none\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [Gun]\nDamage=20\nROF=20\nRange=4\nWarhead=SA\nProjectile=Bullet\n\
             [LongGun]\nDamage=20\nROF=20\nRange=12\nWarhead=SA\nProjectile=Bullet\n\
             [TowerGun]\nDamage=100\nROF=20\nRange=6\nWarhead=SA\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [TOWER]\nStrength=1000\nFoundation=1x1\nPrimary=TowerGun\nIsBaseDefense=yes\nPowered=no\n\
             [PRIZE]\nStrength=500\nFoundation=1x1\nCapturable=yes\n\
             [DEPOT]\nStrength=1000\nFoundation=3x3\nUnitRepair=yes\nNumberImpassableRows=1\n",
        )).expect("safety fixture rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules,0xA436);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        (sim,rules)
    }

    #[test]
    fn supported_ready_fire_does_not_legalize_exposed_tank_group() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let tank=sim.spawn_object("TANK","Americans",16,20,255,&rules).unwrap();
        let tower=sim.spawn_object("TOWER","Russians",19,20,255,&rules).unwrap();
        let mut brain=AssistBrain::new(0xA436);
        {
            let obs=Observation::new(&sim,owner);
            brain.rebuild_census(&rules,&obs);
            let unit=brain.census.units.iter().find(|u|u.entity_id==tank).unwrap();
            assert!(!supported_ready_fire(&brain,&rules,&obs,unit,Goal::Attack {target:tower}));
        }
        sim.spawn_object("TANK","Americans",16,19,255,&rules).unwrap();
        sim.spawn_object("TANK","Americans",17,21,255,&rules).unwrap();
        {
            let obs=Observation::new(&sim,owner);
            brain.rebuild_census(&rules,&obs);
            let unit=brain.census.units.iter().find(|u|u.entity_id==tank).unwrap();
            assert_eq!(obs.engage(&rules,tank,tower),Engage::Ready);
            assert!(!supported_ready_fire(&brain,&rules,&obs,unit,Goal::Attack {target:tower}),
                "three ready short-range tanks must not override a stronger battery");
            assert!(!supported_ready_fire(&brain,&rules,&obs,unit,Goal::AttackMove {cell:(19,20)}));
        }
        sim.entities_mut_for_test()
            .health_mut_for_test(tank)
            .unwrap()
            .set_for_test(40);
        let obs=Observation::new(&sim,owner);
        brain.rebuild_census(&rules,&obs);
        let unit=brain.census.units.iter().find(|u|u.entity_id==tank).unwrap();
        assert!(!supported_ready_fire(&brain,&rules,&obs,unit,Goal::Attack {target:tower}));
    }

    #[test]
    fn safe_standoff_contact_remains_legal() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let arty=sim.spawn_object("ARTY","Americans",10,20,255,&rules).unwrap();
        sim.spawn_object("ARTY","Americans",10,19,255,&rules).unwrap();
        sim.spawn_object("ARTY","Americans",11,21,255,&rules).unwrap();
        let tower=sim.spawn_object("TOWER","Russians",19,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let unit=brain.census.units.iter().find(|u|u.entity_id==arty).unwrap();
        assert_eq!(obs.engage(&rules,arty,tower),Engage::Ready);
        assert!(firing_here(&rules,&obs,unit,tower));
        assert!(supported_ready_fire(&brain,&rules,&obs,unit,Goal::Attack {target:tower}));
    }
    #[test]
    fn overlapping_escape_must_reduce_exposure_without_new_battery() {
        let guns=[Envelope {at:(20,20),reach:6},Envelope {at:(30,20),reach:6}];
        assert!(escape_reduces(&guns,(25,20),(25,27)));
        assert!(!escape_reduces(&guns,(25,20),(25,20)));
        let more=[guns[0],guns[1],Envelope {at:(25,29),reach:4}];
        assert!(!escape_reduces(&more,(25,20),(25,27)));
    }

    #[test]
    fn v91_air_request_history_survives_role_refresh() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[AircraftTypes]\n0=PLANE\n\
             [PLANE]\nStrength=150\nArmor=light\nSpeed=14\n"
        )).expect("air history fixture rules");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA436);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let plane=sim.spawn_object("PLANE","Americans",10,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let actor=brain.census.units.iter().find(|u|u.entity_id==plane).unwrap();
        assert_eq!(actor.slot,Slot::Aircraft);

        let goal=Goal::Stop;
        brain.safety.requested.insert(plane,(goal,100));
        brain.safety.blocked_at.insert(plane,100);
        // Aircraft must not accidentally enter ground injury/caution pools.
        brain.safety.wounded.insert(plane);
        brain.safety.caution_until.insert(plane,100+CAUTION_FRAMES);
        remember_roles(&mut brain,101);
        assert_eq!(brain.safety.requested.get(&plane),Some(&(goal,100)));
        assert_eq!(brain.safety.blocked_at.get(&plane),Some(&100));
        assert!(!brain.safety.wounded.contains(&plane));
        assert!(!brain.safety.caution_until.contains_key(&plane));

        // A temporarily unorderable actor (e.g. native service) is still
        // owned. Do not drop its retry history before it can resume.
        brain.census.units.iter_mut().find(|u|u.entity_id==plane).unwrap().orderable=false;
        remember_roles(&mut brain,100+RETRY_FRAMES-1);
        assert!(brain.safety.requested.get(&plane).is_some_and(|(_,at)|
            (100+RETRY_FRAMES-1u64).saturating_sub(*at)<RETRY_FRAMES));
        remember_roles(&mut brain,100+RETRY_FRAMES);
        assert!(brain.safety.requested.get(&plane).is_some_and(|(_,at)|
            (100+RETRY_FRAMES).saturating_sub(*at)>=RETRY_FRAMES));

        // Player/script takeover must release the assistant's history.
        brain.census.units.iter_mut().find(|u|u.entity_id==plane).unwrap().hand=true;
        remember_roles(&mut brain,200);
        assert!(!brain.safety.requested.contains_key(&plane));
        assert!(!brain.safety.blocked_at.contains_key(&plane));

        // Losing the actor must also release both maps.
        brain.census.units.iter_mut().find(|u|u.entity_id==plane).unwrap().hand=false;
        brain.safety.requested.insert(plane,(goal,201));
        brain.safety.blocked_at.insert(plane,201);
        brain.census.units.retain(|u|u.entity_id!=plane);
        remember_roles(&mut brain,202);
        assert!(!brain.safety.requested.contains_key(&plane));
        assert!(!brain.safety.blocked_at.contains_key(&plane));
    }

    #[test]
    fn retarget_cannot_drop_a_raiders_caution() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let tank=sim.spawn_object("TANK","Americans",8,20,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",22,20,255,&rules).unwrap();
        let tower=sim.spawn_object("TOWER","Russians",19,20,255,&rules).unwrap();
        assert!(sim.apply_command("Americans",&Goal::Move {cell:(8,10)}.command(tank),Some(&rules)));
        let obs=Observation::new(&sim,owner);
        assert!(tactics::effective_reach_against(&rules,&obs,tower,tank)>0);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        brain.tracked.record_goal(0,tank,TrackedKind::Avoid,None,Some((8,10)),Goal::Move {cell:(8,10)});
        // A real prior danger retreat retains its lease after a retask. A
        // generic assault staging Move alone must not create this lease.
        remember_roles(&mut brain,0);
        assert!(!brain.safety.caution_until.contains_key(&tank));
        brain.safety.mark_detour(tank,0);
        remember_roles(&mut brain,0);
        brain.tracked.cancel_for_safety(tank); // previous detour/task is gone
        let mut out=Outbox::default();
        out.want(tank,6,Goal::Attack {target});
        out.resolve();
        review(&mut brain,&rules,&obs,&mut out);
        assert!(!out.orders.iter().any(|o| o.actor==tank && matches!(o.goal,Goal::Attack {..})));
        assert_eq!(brain.tracked.primary_goal(tank),None);
        assert!(!out.orders.iter().any(|o| o.actor==tank && o.goal==Goal::Stop),
            "rejecting a retarget must not cancel a safe existing detour");
    }

    #[test]
    fn mobile_margin_is_not_a_square_around_every_future_capture() {
        assert!(!crosses_mobile_range((8,20),(22,20),(15,26),5));
        assert!(crosses_mobile_range((8,20),(22,20),(15,25),5));
        assert!(crosses_mobile_range((8,20),(22,20),(22,25),5));
        assert!(!crosses_mobile_range((8,20),(22,20),(29,20),5));
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("ENG","Americans",8,20,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",22,20,255,&rules).unwrap();
        sim.spawn_object("TANK","Russians",15,26,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        assert!(!safe_leg(&envelopes(&rules,&obs,actor,&visible,true),(8,20),(22,20),false));
        assert!(specialist_approach_safe(&rules,&obs,actor,target));
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let mut out=Outbox::default();
        out.want(actor,0,Goal::Capture{target});
        out.resolve();
        review(&mut brain,&rules,&obs,&mut out);
        assert!(out.orders.iter().any(|o|o.actor==actor && o.goal==(Goal::Capture{target})));
    }

    #[test]
    fn engineer_new_capture_is_rejected_at_tower_endpoint() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let engineer=sim.spawn_object("ENG","Americans",8,20,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",22,20,255,&rules).unwrap();
        sim.spawn_object("TOWER","Russians",21,18,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        assert!(!specialist_approach_safe(&rules,&obs,engineer,target));
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let mut out=Outbox::default();
        // A direct order from a different pass still faces the final gate.
        out.want(engineer,0,Goal::Capture {target});
        out.resolve();
        review(&mut brain,&rules,&obs,&mut out);
        assert!(!out.orders.iter().any(|o| o.actor==engineer && matches!(o.goal,Goal::Capture {..})));
    }

    #[test]
    fn ongoing_native_capture_is_stopped_when_new_tower_covers_it() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let engineer=sim.spawn_object("ENG","Americans",8,20,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",22,20,255,&rules).unwrap();
        assert!(sim.apply_command("Americans",&Goal::Capture {target}.command(engineer),Some(&rules)));
        sim.spawn_object("TOWER","Russians",21,18,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let unit=brain.census.units.iter().find(|u|u.entity_id==engineer).unwrap();
        assert_eq!(native_goal(&obs,unit),Some(Goal::Capture {target}));
        let mut out=Outbox::default();
        review(&mut brain,&rules,&obs,&mut out); // no new proposed order
        assert!(out.orders.iter().any(|o| o.actor==engineer && o.goal==Goal::Stop));
    }

    #[test]
    fn no_bay_casualty_cannot_be_retasked_until_health_returns() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let arty=sim.spawn_object("ARTY","Americans",8,20,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",26,20,255,&rules).unwrap();
        sim.entities_mut_for_test()
            .health_mut_for_test(arty)
            .unwrap()
            .set_for_test(20);
        let mut brain=AssistBrain::new(0xA436);
        {
            let obs=Observation::new(&sim,owner);
            brain.rebuild_census(&rules,&obs);
            brain.census.rally=Some((8,20));
            let mut out=Outbox::default();
            recover(&mut brain,&rules,&obs,0,&mut out);
            out.want(arty,6,Goal::Attack {target});
            out.resolve();
            review(&mut brain,&rules,&obs,&mut out);
            assert!(brain.tracked.held(0,arty));
            assert!(!out.orders.iter().any(|o| o.actor==arty));
        }
        // Partial healing above the entry floor is not sufficient.
        sim.entities_mut_for_test()
            .health_mut_for_test(arty)
            .unwrap()
            .set_for_test(45);
        {
            let obs=Observation::new(&sim,owner);
            brain.rebuild_census(&rules,&obs);
            let mut out=Outbox::default();
            recover(&mut brain,&rules,&obs,1,&mut out);
            assert!(brain.safety.wounded.contains(&arty));
        }
        // Once a legal bay appears, the wounded actor should seek it.
        let depot=sim.spawn_object("DEPOT","Americans",13,20,255,&rules).unwrap();
        {
            let obs=Observation::new(&sim,owner);
            brain.rebuild_census(&rules,&obs);
            let mut out=Outbox::default();
            recover(&mut brain,&rules,&obs,2,&mut out);
            assert!(out.orders.iter().any(|o| o.actor==arty && o.goal==(Goal::Enter {target:depot})));
        }
        sim.entities_mut_for_test()
            .health_mut_for_test(arty)
            .unwrap()
            .set_for_test(70);
        let obs=Observation::new(&sim,owner);
        brain.rebuild_census(&rules,&obs);
        let mut out=Outbox::default();
        recover(&mut brain,&rules,&obs,3,&mut out);
        assert!(!brain.safety.wounded.contains(&arty));
        assert!(!brain.tracked.held(3,arty));
    }

    #[test]
    fn safe_standoff_shot_is_not_a_charge_into_the_target() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let arty=sim.spawn_object("ARTY","Americans",8,20,255,&rules).unwrap();
        let tower=sim.spawn_object("TOWER","Russians",18,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let unit=brain.census.units.iter().find(|u|u.entity_id==arty).unwrap();
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let guns=envelopes(&rules,&obs,arty,&visible,false);
        assert_eq!(obs.engage(&rules,arty,tower),Engage::Ready);
        assert!(!unsafe_goal(&rules,&obs,unit,&guns,Goal::Attack {target:tower}));
    }

    #[test]
    fn unapproved_rifle_pursuit_is_vetoed_but_safe_artillery_is_preserved() {
        let (mut sim,rules)=scene();
        let owner=sim.interner.intern("Americans");
        let rifle=sim.spawn_object("RIFLE","Americans",8,19,255,&rules).unwrap();
        let arty=sim.spawn_object("ARTY","Americans",8,20,255,&rules).unwrap();
        let tower=sim.spawn_object("TOWER","Russians",18,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let mut out=Outbox::default();
        out.want(rifle,6,Goal::Attack {target:tower});
        out.want(arty,6,Goal::Attack {target:tower});
        out.resolve();
        review(&mut brain,&rules,&obs,&mut out);
        assert!(!out.orders.iter().any(|o| o.actor==rifle && matches!(o.goal,Goal::Attack {..})));
        assert!(out.orders.iter().any(|o| o.actor==arty && o.goal==(Goal::Attack {target:tower})));
    }

    #[test]
    fn u21_air_capacity_needs_observed_payload_work(){
        let mut d=Director::default();
        assert!(d.air_purchase_due(1000));
        assert!(!d.air_capacity_due(1000));
        d.air_last_release=Some(950);
        assert!(d.air_capacity_due(1000));
        d.air_idle_since=Some(500);
        assert!(!d.air_purchase_due(1000));
        assert!(!d.air_capacity_due(1000));
        d.air_idle_since=None;
        assert!(!d.air_capacity_due(2000));
    }

    #[test]
    fn u20_shared_route_failure_is_directional_and_role_specific(){
        let mut d=Director::default();
        assert!(d.specialist_route(false,(10,10),(30,10)));
        d.remember_leg(false,(20,10),3,100);
        assert!(!d.specialist_route(false,(10,10),(30,10)));
        assert!(d.specialist_route(true,(10,10),(30,10)));
        assert!(d.specialist_route(false,(20,10),(10,10)));
        assert!(d.specialist_route(false,(20,10),(18,10)));
        assert!(d.specialist_route(false,(10,20),(30,20)));
    }

    #[test]
    fn health_hysteresis_is_not_the_entry_threshold() {
        assert!(recovery_floor(false)>entry_floor(false));
        assert!(recovery_floor(true)>entry_floor(true));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod ap020_r2_control_response_tests {
    use super::*;
    #[test]
    fn ap020_r2_control_response_priority_is_bounded_and_specific(){
        let mut director=Director::default();
        director.control_response_after.insert(42,1000);
        assert!(director.recent_control_response(42,999));
        assert!(!director.recent_control_response(42,1000));
        assert!(!director.recent_control_response(43,999));
    }
}
