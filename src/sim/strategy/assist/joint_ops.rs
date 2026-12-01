//! V38 joint operations: a small, committed screen and real rear fire support
//! make a *visible* high-value neutral prize safe for the existing engineer
//! Capture/escort pipeline. The remaining Attack fist, the Defend squad,
//! Harass and Scout continue doing their own jobs.
//!
//! There is exactly one operation per house, with durable actor membership and
//! a fixed objective. Only native Move/Attack/AttackMove/Guard goals are sent;
//! never create a building, teleport a soldier or attack an object in fog.
//! In particular a submitted Capture is not an ownership receipt. Every order
//! is checked by native admission and L2 feedback as usual.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::control::brain::Outbox;
use crate::sim::control::observation::{EnemyEntity, Observation};

use super::AssistBrain;
use super::asset_ops::CoalitionStatus;
use super::census::{Slot, Unit};
use super::orders;
use super::squads::Role;
use super::tracked::TrackedKind;
use super::{advance, squared_distance, tactics};

const PLAN_INTERVAL: u64 = 90;
// At least one actual mobile screen. Strength, not a global head-count
// quota, determines the size of a clearance detachment.
const MIN_FRONT:usize=1;
const ASSEMBLE_LIMIT: u64 = 840;
const CLEAR_LIMIT: u64 = 1_200;
const SCREEN_LIMIT: u64 = 1_050;
const RETRY_DELAY: u64 = 1_350;
const ORDERS_PER_FRAME: usize = 4;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Stage {
    Assemble,
    Clear,
    Screen,
    Withdraw,
}

#[derive(Debug)]
struct Operation {
    prize: u64,
    cell: (u16,u16),
    rally: (u16,u16),
    changed:u64,
    progress:u64,
    best_distance:BTreeMap<u64,i32>,
    threat_hp:BTreeMap<u64,i32>,
    stage: Stage,
    /// Bounded evidence of why this operation released the fighting force;
    /// a failed Capture is not proof that the attacking units did nothing.
    exit_reason: &'static str,
    front: BTreeSet<u64>,
    rear: BTreeSet<u64>,
    /// Only orders issued *by this director*. On release we must not erase
    /// a newer dodge, escort or player-authorized order on the same actor.
    own_orders: BTreeMap<u64, (TrackedKind, Goal)>,
}

impl Operation {
    fn contains(&self, actor: u64) -> bool {
        self.front.contains(&actor) || self.rear.contains(&actor)
    }

    fn withdraw(&mut self, reason:&'static str, now:u64) {
        self.exit_reason=reason;
        self.move_to(Stage::Withdraw,now);
    }

    /// A claimed engineer only extends the screen deadline when its owner
    /// actually records new progress. Re-reading an unchanged live job must
    /// not grant another whole Screen interval every 15 ticks.
    fn observe_screen_progress(&mut self, jobs:&super::tasks::TaskLedger) {
        if self.stage!=Stage::Screen {return;}
        for (_,job) in jobs.entries() {
            if job.kind==super::tasks::JobKind::Engineer
                &&job.target==Some(self.prize) {
                self.progress=self.progress.max(job.last_progress);
            }
        }
    }

    fn move_to(&mut self, stage: Stage, now: u64) {
        if self.stage != stage {
            log::info!("auto play: joint operation {} {:?} -> {:?} at tick {}",
                self.prize, self.stage, stage, now);
            self.stage = stage;
            self.changed=now;
            self.progress=now;
            self.best_distance.clear();
            self.threat_hp.clear();
        }
    }
}

/// A dedicated director, not a new native TeamClass or an all-map enemy AI.
#[derive(Debug, Default)]
pub(super) struct Director {
    active: Option<Operation>,
    retry_after: BTreeMap<u64,u64>,
    /// Repeating the same no-progress excursion is not a new opportunity.
    /// Cooling just this prize does not block ordinary attacks on its guards.
    stagnant_attempts:BTreeMap<u64,u8>,
    next_plan: u64,
    completed: u32,
    withdrawn: u32,
}

impl Director {
    pub(super) fn reserves(&self, actor: u64) -> bool {
        self.active.as_ref().is_some_and(|op| op.contains(actor))
    }

    pub(super) fn prize(&self) -> Option<u64> {
        self.active.as_ref().and_then(|op|
            (op.stage != Stage::Withdraw).then_some(op.prize))
    }

    fn finish(&mut self, brain: &mut AssistBrain, op: Operation,
        rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,success:bool,now:u64,
    ){
        // A repeatedly unproductive clearing expedition must not monopolize
        // four or five tanks every ~1,350 frames. The cooldown belongs to
        // this *prize's joint escort*, never to the visible defenders or
        // ordinary siege. A new ordinary shot can still destroy blockers.
        let stale=!success && matches!(op.exit_reason,
            "clear-no-position-or-damage-progress"|
            "clear-insufficient-live-firepower"|
            "assemble-no-position-progress");
        let attempts=if stale {
            let count=self.stagnant_attempts.entry(op.prize).or_insert(0);
            *count=count.saturating_add(1).min(3);
            *count
        }else{
            self.stagnant_attempts.remove(&op.prize);
            0
        };
        let retry=RETRY_DELAY.saturating_add(u64::from(attempts).saturating_mul(900));
        self.retry_after.insert(op.prize,now.saturating_add(retry));
        if success { self.completed = self.completed.saturating_add(1); }
        else { self.withdrawn = self.withdrawn.saturating_add(1); }
        for id in op.front.union(&op.rear){brain.census.detached.remove(id);}
        let visible:Vec<_>=if success{Vec::new()}else{obs.visible_enemy_entities().collect()};
        for (actor,(kind,goal)) in op.own_orders{
            if brain.tracked.primary_goal(actor)!=Some(goal){continue;}
            brain.tracked.forget_primary(actor);
            brain.tracked.void(actor,kind);
            if success||out.ordered_this_frame(actor){continue;}
            let Some(u)=brain.census.unit(actor)else{continue;};
            if !u.controllable()||u.in_service()||brain.census.exclusive.contains(&actor){continue;}
            let firing=obs.attack_target(actor).is_some_and(|target|
                obs.visible_enemy_contains(target)&&obs.engage(rules,actor,target)
                    ==crate::sim::control::observation::Engage::Ready
                &&obs.can_contribute_attack(rules,actor,target));
            if firing{continue;}
            // Only cancel a stale native march when its own route is now
            // unsafe. The ordinary planner can take over a safe movement
            // without an intermediate Stop/return-to-rally cycle.
            let cell=match goal{
                Goal::Move{cell}|Goal::AttackMove{cell}|Goal::GuardAt{cell}=>Some(cell),
                Goal::Attack{target} if obs.attack_target(actor)==Some(target)
                    &&obs.visible_enemy_contains(target)=>obs.observed_object_cell(target),
                _=>None,
            };
            if cell.is_some_and(|at|matches!(goal,Goal::Attack{..})
                    ||obs.destination(actor)==Some(at))
                &&cell.is_some_and(|at|!super::safety::safe_attack_leg(rules,obs,u,at,&visible)){
                let _=out.want(actor,0,Goal::Stop);
            }
        }
        log::info!("auto play: joint operation {} ends success={} reason={} completed={} withdrawn={} retry_frames={} consecutive_stalls={}",
            op.prize, success, if success{"owned"}else{op.exit_reason},
            self.completed, self.withdrawn, retry, attempts);
    }

    /// Only currently visible fighters can be assigned. No captured MCV,
    /// specialist, hero, suicide unit, harvester, transport or player scope
    /// ever becomes an expendable front-line body in this operation.
    fn candidate(brain: &AssistBrain, obs: &Observation<'_>, unit: &Unit,
        members: &BTreeSet<u64>,
    ) -> bool {
        members.contains(&unit.entity_id)
            && matches!(unit.slot, Slot::Infantry | Slot::Vehicle)
            && brain.census.available(unit) && unit.traits.armed
            && !unit.traits.aircraft && !unit.traits.suicide
            && !unit.traits.irreplaceable && !unit.traits.yard_maker
            && !unit.traits.harvester && !unit.traits.carries
            && !obs.is_deployed(unit.entity_id)
            && unit.health_permille >= 650 && unit.points > 0
            && !brain.crate_claims.contains_key(&unit.entity_id)
            && !brain.crate_returns.contains_key(&unit.entity_id)
            && !brain.specialist_shuttles.contains_key(&unit.entity_id)
            && !brain.specialist_shuttles.values().any(|job|
                job.has_passenger(unit.entity_id))
            && !brain.asset_ops.has_muster(unit.entity_id)
            && !brain.escorts.values().any(|escort| escort.guard == unit.entity_id)
            && !brain.tracked.tasks.get(unit.entity_id).is_some()
    }

    fn create(brain: &AssistBrain, rules: &RuleSet,
        obs: &Observation<'_>, retry: &mut BTreeMap<u64,u64>,
    ) -> Option<Operation> {
        if brain.director.under_attack_now() || brain.director.recovering_under_fire()
            || brain.mobilization.active()
            || brain.siege_charge.is_some()
            || brain.blackout.is_some()
        { return None; }
        let attack = brain.squads.squad(Role::Attack)?;
        // Already committed distant fronts remain excluded below.
        // Do not reserve an arbitrary number of idle attackers at home.
        let main_available=super::readiness::attack_members(brain);
        if main_available==0{return None;}
        let home = brain.census.base_cell?;
        let eligible: Vec<Unit> = brain.census.units.iter().copied()
            .filter(|unit| Self::candidate(brain, obs, unit, &attack.members))
            .collect();
        if eligible.len()<MIN_FRONT {return None;}
        let screen_cells:Vec<_>=eligible.iter().filter(|u|u.health_permille>=600
            && super::census::ground_combatant(rules,obs,u)
            && advance::fire_support::support_reach(rules,obs,u)<7)
            .map(|u|u.cell).collect();
        let targets=brain.asset_ops.coalition_targets(rules,obs,home,retry,&screen_cells);
        // Bound path work per planning visit, not the number of objectives.
        // Failed candidates cool individually so the next review reaches
        // other regions. This never creates an attack prohibition.
        for (prize,cell) in targets.into_iter().take(3){
            if let Some(op)=Self::create_for(brain,rules,obs,home,prize,cell,
                main_available,eligible.clone()){return Some(op);}
            retry.insert(prize,obs.tick().saturating_add(360));
            log::debug!("auto play: stable_u17_clearance_deferred tick={} target={prize}",obs.tick());
        }
        None
    }

    fn create_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        home:(u16,u16),prize:u64,cell:(u16,u16),main_available:usize,
        mut eligible:Vec<Unit>)->Option<Operation>{
        // A clearance task must have a plausible specialist continuation.
        // A currently threatened route can become safe after clearance; only
        // the preparation leg and actual connected entrance are required now.
        let type_id=obs.visible_map_structures().find(|e|e.entity_id==prize)?.type_id;
        let site=EnemyEntity{entity_id:prize,type_id,cell};
        let engineer_route=brain.census.ferry_capture_prizes.contains(&prize)
            ||brain.census.units.iter().any(|u|u.traits.engineer&&u.controllable()
                &&!u.in_service()&&brain.tracked.tasks.get(u.entity_id).is_none()
                &&obs.can_take_building(rules,u.entity_id,prize)
                &&obs.entity_type(rules,u.entity_id).is_some_and(|ty|
                    orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,prize)));
        if !engineer_route {
            let visible:Vec<_>=obs.visible_enemy_entities().collect();
            let recruit=super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
                .any(|(ty,_)|ty.engineer
                    &&obs.can_build(rules,ty,false)!=crate::sim::production::CanBuild::No
                    &&obs.has_producer(rules,ty)
                    &&super::regional_production::options(brain,rules,obs,ty).into_iter().any(|producer|
                        super::regional_production::ground_route(rules,obs,ty,producer,site.cell,
                            Some(prize),&visible,false)));
            if !recruit{return None;}
        }
        // Far-away reserve bodies must not make the search quadratic on
        // twenty-thousand-object / 120-house scenarios. Sort once, evaluate
        // weapons and zone queries for only the nearest eligible detachment.
        eligible.retain(|unit|!advance::ordinary::committed_elsewhere(brain,unit.entity_id,cell));
        eligible.sort_by_key(|unit|
            (squared_distance(unit.cell, cell), unit.entity_id));
        let front: Vec<Unit> = eligible.iter().copied().filter(|unit|
            advance::fire_support::support_reach(rules, obs, unit) < 7).collect();
        if front.len() < MIN_FRONT { return None; }
        let local=front.iter().filter(|u|squared_distance(u.cell,cell)<=24*24)
            .take(MIN_FRONT).count()>=MIN_FRONT;
        let approach=if local {
            front.iter().min_by_key(|u|(squared_distance(u.cell,cell),u.entity_id))
                .map_or(home,|u|u.cell)
        }else{home};
        let post=choose_rally(rules,obs,approach,cell,&front)
            .or_else(||choose_rally(rules,obs,home,cell,&front))?;
        eligible.retain(|unit|orders::reachable(rules,obs,unit.entity_id,post)
            && !tactics::unsafe_post(rules,obs,unit.entity_id,post)
            && tactics::lethal_approach(rules,obs,unit.entity_id,unit.cell,post).is_none());
        let mut screen: Vec<Unit> = eligible.iter().copied().filter(|unit|
            advance::fire_support::support_reach(rules, obs, unit) < 7).collect();
        let mut guns: Vec<Unit> = eligible.iter().copied().filter(|unit|
            advance::fire_support::support_reach(rules, obs, unit) >= 7).collect();
        screen.sort_by_key(|unit| (squared_distance(unit.cell, post), unit.entity_id));
        guns.sort_by_key(|unit| (squared_distance(unit.cell, post), unit.entity_id));
        if screen.len() < MIN_FRONT { return None; }
        // Use the same forecast BEFORE borrowing units that Clear uses
        // AFTER arrival. Never create a four-man operation already known
        // to lose. If possible, use a modest larger coherent detachment.
        let threats=operation_threats(rules,obs,prize,cell);
        let required=super::squads::required_front_points(&brain.census,rules,obs,cell);
        let available=main_available.min(eligible.len());
        screen.sort_by_cached_key(|u|(
            !threats.iter().any(|e|obs.can_contribute_attack(rules,u.entity_id,e.entity_id)),
            squared_distance(u.cell,post),std::cmp::Reverse(u.points),u.entity_id));
        if !threats.is_empty()&&!screen.iter().chain(guns.iter()).any(|u|
            threats.iter().any(|e|obs.can_contribute_attack(rules,u.entity_id,e.entity_id))){
            return None;
        }
        // Prefer useful weapons over merely counting rear vehicles. A
        // compatible standoff gun may be the only way to remove a battery.
        guns.retain(|u|threats.iter().any(|e|
            obs.can_contribute_attack(rules,u.entity_id,e.entity_id)));
        let mut assigned_front=BTreeSet::new();
        let mut assigned_rear=BTreeSet::new();
        let mut strength=0i32;
        // One actual frontliner is required before supporting guns.
        let Some(first)=screen.first()else{return None;};
        assigned_front.insert(first.entity_id);
        strength=strength.saturating_add(first.points);
        for gun in &guns {
            if assigned_front.len()+assigned_rear.len()>=available{break;}
            if strength>=required && !assigned_rear.is_empty(){break;}
            assigned_rear.insert(gun.entity_id);
            strength=strength.saturating_add(gun.points);
        }
        for unit in screen.iter().skip(1) {
            if strength>=required||assigned_front.len()+assigned_rear.len()>=available{break;}
            assigned_front.insert(unit.entity_id);
            strength=strength.saturating_add(unit.points);
        }
        if strength<required {
            if obs.tick()%450==0{
                log::info!("auto play: stable_u15_joint_insufficient tick={} target={prize} points={strength} required={required}",obs.tick());
            }
            return None;
        }
        log::info!("auto play: joint operation assembles prize={} cell={:?} rally={:?} front={} guns={}",
            prize, cell, post, assigned_front.len(), assigned_rear.len());
        Some(Operation {
            prize,cell,rally:post,changed:obs.tick(),progress:obs.tick(),
            best_distance:BTreeMap::new(),threat_hp:BTreeMap::new(),
            stage:Stage::Assemble,exit_reason:"not-yet-failed",
            front:assigned_front,rear:assigned_rear,
            own_orders: BTreeMap::new(),
        })
    }

    pub(super) fn run(brain: &mut AssistBrain, rules: &RuleSet,
        obs: &Observation<'_>, out: &mut Outbox,
    ) {
        let now = obs.tick();
        let mut director = std::mem::take(&mut brain.joint_ops);
        director.retry_after.retain(|_, until| *until > now);
        if director.active.is_none() && now >= director.next_plan {
            director.next_plan = now.saturating_add(PLAN_INTERVAL);
            director.active = Self::create(brain,rules,obs,&mut director.retry_after);
        }
        let Some(mut op) = director.active.take() else {
            brain.joint_ops = director;
            return;
        };
        // An operation is one bounded strategic task, not a per-frame enemy
        // scanner. An actual home raid must still preempt it immediately.
        if now%15!=0&&!obs.owns_object(op.prize)
            &&!(brain.director.under_attack_now()&&brain.census.base_cell.is_some_and(|home|
                advance::cell_distance(home,op.cell)<=24)) {
            director.active = Some(op);
            brain.joint_ops = director;
            return;
        }
        let reassigned:Vec<_>=op.front.union(&op.rear).copied().filter(|id|
            !brain.census.unit(*id).is_some_and(|u|u.controllable()&&!u.in_service())
            ||brain.census.exclusive.contains(id)).collect();
        for id in reassigned {
            if let Some((kind,goal))=op.own_orders.remove(&id)
                &&brain.tracked.primary_goal(id)==Some(goal) {
                brain.tracked.void(id,kind);
                brain.tracked.forget_primary(id);
            }
            op.front.remove(&id);
            op.rear.remove(&id);
        }
        let status = brain.asset_ops.coalition_status(obs, op.prize);
        // Neither new fog information nor a unit death is inferred here.
        // Our own roster and an actually owned building are lawful inputs.
        let roster: Vec<Unit> = brain.census.units.iter().copied()
            .filter(|unit| op.contains(unit.entity_id) && brain.census.available(unit)
                && unit.health_permille >= 350)
            .collect();
        let home_emergency=brain.director.under_attack_now()
            &&brain.census.base_cell.is_some_and(|home|
                advance::cell_distance(home,op.cell)<=24);
        let revoked=home_emergency||!obs.forces_enabled()
            ||op.front.is_empty()
            ||matches!(status,CoalitionStatus::Unavailable);
        // A remote operation does not automatically fail on a base raid,
        // a temporary dodge or an independent siege elsewhere.
        // Unseen target: no new hostile entity orders; wait for observation.
        if status==CoalitionStatus::Unseen&&!revoked {
            if now.saturating_sub(op.progress)<CLEAR_LIMIT {
                director.active=Some(op);brain.joint_ops=director;return;
            }
        }
        if obs.owns_object(op.prize)||status==CoalitionStatus::Owned {
            super::advanced::adopt_capture_screen(brain,rules,obs,op.prize,op.cell,
                op.front.iter().copied());
            director.finish(brain,op,rules,obs,out,true,now);
            brain.joint_ops = director;
            return;
        }
        if revoked||status==CoalitionStatus::Unseen {
            let reason=if home_emergency{"base-defense-preempted"}
                else if !obs.forces_enabled(){"forces-domain-disabled"}
                else if op.front.is_empty(){"front-cohort-lost"}
                else if status==CoalitionStatus::Unavailable{"prize-unavailable"}
                else{"prize-out-of-sight"};
            op.withdraw(reason,now);
        }
        if op.stage == Stage::Assemble {
            for u in &roster {
                let distance=advance::cell_distance(u.cell,op.rally);
                let best=op.best_distance.entry(u.entity_id).or_insert(i32::MAX);
                if distance<*best{*best=distance;op.progress=now;}
            }
            let elapsed=now.saturating_sub(op.progress);
            let fronts_here = roster.iter().filter(|unit|
                op.front.contains(&unit.entity_id)
                    && advance::cell_distance(unit.cell, op.rally) <= 9).count();
            let guns_here = op.rear.is_empty() || roster.iter().any(|unit|
                op.rear.contains(&unit.entity_id)
                    && advance::cell_distance(unit.cell, op.rally) <= 16);
            let here=roster.iter().filter(|u|advance::cell_distance(u.cell,op.rally)<=16)
                .map(|u|u.points).fold(0i32,i32::saturating_add);
            if fronts_here>=MIN_FRONT&&guns_here
                &&super::squads::outguns(&brain.census,rules,obs,op.cell,here) {
                op.move_to(Stage::Clear, now);
            } else if elapsed >= ASSEMBLE_LIMIT {
                op.withdraw("assemble-no-position-progress",now);
            }
        }
        // Only currently *visible* and operational defences count. Unarmed
        // enemy buildings are not enemies to destroy before Capture.
        let threats=operation_threats(rules,obs,op.prize,op.cell);
        if op.stage==Stage::Clear{
            // Reaching a closer real firing region is progress even before
            // the first HP change. Repeated movement at equal distance is not.
            for u in &roster{
                let distance=advance::cell_distance(u.cell,op.cell);
                let best=op.best_distance.entry(u.entity_id).or_insert(distance);
                if distance<*best{*best=distance;op.progress=now;}
            }
            for enemy in &threats{
                if let Some(hp)=obs.health(enemy.entity_id) {
                    if op.threat_hp.insert(enemy.entity_id,hp).is_some_and(|old|hp<old){
                        op.progress=now;
                    }
                }
            }
            let elapsed=now.saturating_sub(op.progress);
            if threats.is_empty() && matches!(status,
                CoalitionStatus::Open | CoalitionStatus::Capturing)
            { op.move_to(Stage::Screen, now); }
            else if elapsed >= CLEAR_LIMIT {
                op.withdraw("clear-no-position-or-damage-progress",now);
            } else {
                let ours=roster.iter().map(|u|u.points).fold(0i32,i32::saturating_add);
                // Pause a weak/incomplete force; no whole-column recall
                // just because one member temporarily left readiness.
                if !super::squads::outguns(&brain.census,rules,obs,op.cell,ours)
                    &&now.saturating_sub(op.progress)>=CLEAR_LIMIT/2 {
                    op.withdraw("clear-insufficient-live-firepower",now);
                }
            }
        }
        if op.stage==Stage::Screen {
            // Extend the window only on an engineer's last *observed*
            // progress, not on every frame while its job happens to exist.
            op.observe_screen_progress(&brain.tracked.tasks);
            let elapsed=now.saturating_sub(op.progress);
            if status == CoalitionStatus::Threatened && !threats.is_empty() {
                op.move_to(Stage::Clear, now);
            } else if elapsed >= SCREEN_LIMIT {
                // This window gives production and the existing Capture
                // pipeline time to send an engineer; it cannot hold the fist
                // hostage forever if L2 repeatedly refuses the capture.
                op.withdraw("capture-no-confirmed-ownership",now);
            }
        }
        if op.stage==Stage::Withdraw{
            director.finish(brain,op,rules,obs,out,false,now);
        }else{
            Self::command(brain, rules, obs, out, &mut op, &roster, &threats);
            director.active = Some(op);
        }
        brain.joint_ops = director;
    }

    fn order(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
        out: &mut Outbox, op: &mut Operation, unit: u64,
        kind: TrackedKind, target: Option<u64>, cell: Option<(u16,u16)>,
        goal: Goal,
    ) -> bool {
        if out.ordered_this_frame(unit) { return false; }
        if orders::issue_tracked(&mut brain.tracked, brain.trace, out,
            rules, obs, unit, kind, target, cell, goal)
        {
            op.own_orders.insert(unit, (kind, goal));
            true
        } else { false }
    }

    fn command(brain: &mut AssistBrain, rules: &RuleSet,
        obs: &Observation<'_>, out: &mut Outbox, op: &mut Operation,
        roster: &[Unit], threats: &[EnemyEntity],
    ) {
        let mut orders_left = ORDERS_PER_FRAME;
        // Long-range guns never get the same frontal AttackMove as a tank.
        // Reuse V35's native-weapon-aware posts, Gunner mode and MinimumRange.
        if matches!(op.stage, Stage::Clear | Stage::Screen) && !op.rear.is_empty() {
            let members: Vec<&Unit> = roster.iter().filter(|unit|
                op.front.contains(&unit.entity_id) || op.rear.contains(&unit.entity_id))
                .collect();
            let before: BTreeSet<u64> = out.orders.iter().map(|order| order.actor).collect();
            let _ = advance::fire_support::push_coordinated(brain, rules, obs, out,
                &members, op.cell);
            for id in &op.rear {
                if before.contains(id) || !out.ordered_this_frame(*id) { continue; }
                if let (Some(kind), Some(goal)) = (brain.tracked.live_kind(obs.tick(), *id),
                    brain.tracked.primary_goal(*id))
                {
                    op.own_orders.insert(*id, (kind, goal));
                }
            }
        }
        // Materialize member references before mutating the operation's
        // order ledger; keeping a filter closure borrowing `op.front` alive
        // would overlap the mutable operation borrow in `Self::order`.
        let front: Vec<&Unit> = roster.iter().filter(|unit|
            op.front.contains(&unit.entity_id)).collect();
        for unit in front {
            if orders_left == 0 { break; }
            if out.ordered_this_frame(unit.entity_id)
                || brain.tracked.pending_resume(obs.tick(), unit.entity_id).is_some()
            { continue; }
            if obs.attack_target(unit.entity_id).is_some_and(|target|
                threats.iter().any(|e|e.entity_id==target)
                &&obs.engage(rules,unit.entity_id,target)==crate::sim::control::observation::Engage::Ready
                &&obs.can_contribute_attack(rules,unit.entity_id,target))
            {continue;}
            let desired=match op.stage {
                Stage::Assemble => {
                    (advance::cell_distance(unit.cell,op.rally)>9)
                        .then_some((TrackedKind::AttackMove,None,Some(op.rally),
                            Goal::AttackMove{cell:op.rally}))
                },
                Stage::Clear => {
                    let reachable_threat = threats.iter().filter(|enemy|
                        // An escort is not a sacrificial tank. Live towers
                        // which outrange it are assigned to the counter
                        // production/rear-gun commander, not this frontliner.
                        !super::siege_counter::avoid_solo_tower_attack(
                            rules,obs,unit.entity_id,enemy.entity_id)
                        && obs.can_contribute_attack(rules,unit.entity_id,enemy.entity_id)
                        && orders::admits(rules, obs, unit.entity_id,
                            &Goal::Attack { target: enemy.entity_id })
                        && (obs.engage(rules,unit.entity_id,enemy.entity_id)
                            ==crate::sim::control::observation::Engage::Ready
                            || advance::cell_distance(unit.cell,enemy.cell)
                                <=tactics::effective_reach_against(rules,obs,unit.entity_id,enemy.entity_id)+2)
                        && (!tactics::unfavourable_direct_trade(rules,obs,unit.entity_id,enemy.entity_id)
                            || tactics::supported_direct_trade(&brain.census,rules,obs,
                                unit.entity_id,enemy.entity_id,unit.cell))
                    ).min_by_key(|enemy|(
                        obs.engage(rules,unit.entity_id,enemy.entity_id)
                            !=crate::sim::control::observation::Engage::Ready,
                        !obs.entity_type(rules,enemy.entity_id).is_some_and(|ty|
                            super::siege_counter::dangerous_battery(rules,ty)),
                        tactics::shots_to_finish(rules,obs,unit.entity_id,enemy.entity_id),
                        advance::cell_distance(enemy.cell,unit.cell),enemy.entity_id,
                    ));
                    if let Some(enemy) = reachable_threat {
                        Some((TrackedKind::Attack, Some(enemy.entity_id),
                            Some(enemy.cell), Goal::Attack { target: enemy.entity_id }))
                    } else {
                        // Lack of a shot is not permission to pull a live
                        // local screen back to its old assembly point.
                        safe_approach(rules,obs,unit,op.rally,op.cell)
                            .filter(|post|advance::cell_distance(unit.cell,*post)>3
                                &&advance::cell_distance(*post,op.cell)<advance::cell_distance(unit.cell,op.cell))
                            .map(|post|(TrackedKind::AttackMove,None,Some(post),
                                Goal::AttackMove{cell:post}))
                    }
                }
                Stage::Screen => {
                    // If no nearer safe perimeter post exists, hold this
                    // already advanced screen in place instead of dragging
                    // it all the way back to its former assembly rally.
                    let post = safe_approach(rules, obs, unit, op.rally, op.cell)
                        .unwrap_or(unit.cell);
                    if advance::cell_distance(unit.cell,post) <= 3 {
                        Some((TrackedKind::Guard, None, None, Goal::Guard))
                    } else {
                        Some((TrackedKind::AttackMove, None, Some(post),
                            Goal::AttackMove { cell: post }))
                    }
                }
                Stage::Withdraw => None,
            };
            let Some((kind,target,cell,goal)) = desired else { continue };
            if (kind == TrackedKind::AttackMove &&
                obs.destination(unit.entity_id) == cell)
                || (kind == TrackedKind::Attack &&
                    obs.attack_target(unit.entity_id) == target) { continue; }
            if Self::order(brain,rules,obs,out,op,unit.entity_id,
                kind,target,cell,goal)
            { orders_left -= 1; }
        }
        // The second echelon has a rendezvous too. Without this leg guns
        // remained at the factory while the three screening tanks waited for
        // them forever, so an otherwise ready operation timed out at Rally.
        if op.stage == Stage::Assemble {
            let rear: Vec<&Unit> = roster.iter().filter(|unit|
                op.rear.contains(&unit.entity_id)).collect();
            for gun in rear {
                if orders_left == 0 { break; }
                if out.ordered_this_frame(gun.entity_id)
                    || obs.destination(gun.entity_id) == Some(op.rally)
                    || advance::cell_distance(gun.cell, op.rally) <= 10
                    || !orders::reachable(rules, obs, gun.entity_id, op.rally)
                    || tactics::unsafe_post(rules, obs, gun.entity_id, op.rally)
                    || tactics::lethal_approach(rules, obs,
                        gun.entity_id, gun.cell, op.rally).is_some()
                { continue; }
                if Self::order(brain,rules,obs,out,op,gun.entity_id,
                    TrackedKind::Move, None, Some(op.rally),
                    Goal::Move { cell: op.rally })
                { orders_left -= 1; }
            }
        }
    }

}

fn operation_threats(rules:&RuleSet,obs:&Observation<'_>,prize:u64,cell:(u16,u16))->Vec<EnemyEntity> {
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut threats=super::site_risk::fixed_capture_blockers(rules,obs,prize,cell,&visible);
    // Share the capture owner's actual fire-coverage geometry. The old
    // <=16-cell window missed distant mobile artillery that could still
    // keep Phase::Secure and block every engineer indefinitely.
    threats.extend(super::site_risk::mobile_capture_fire_blockers(
        rules,obs,prize,cell,&visible));
    let included:BTreeSet<_>=threats.iter().map(|e|e.entity_id).collect();
    threats.extend(visible.into_iter().filter(|enemy|!included.contains(&enemy.entity_id)
        && advance::cell_distance(enemy.cell,cell)<=16
        && obs.object_type(rules,enemy.type_id).is_some_and(|ty|
            super::convergence::mobile_threat(rules,obs,enemy)
                || super::siege_counter::dangerous_battery(rules,ty)
                    && obs.visible_enemy_building_operational(rules,enemy.entity_id)))
        );
    threats
}

/// Pick a rally along the *actual* vector toward home. An oblique base
/// relation must not be treated like a 45-degree diagonal: that could place
/// every rally candidate off the map while a connected approach existed.
fn rally_candidate(home:(u16,u16),target:(u16,u16),radius:i64,offset:i64)
    ->Option<(u16,u16)> {
    let mut dx=i64::from(home.0)-i64::from(target.0);
    let dy=i64::from(home.1)-i64::from(target.1);
    if dx==0 && dy==0 {dx=1;}
    let span=dx.abs().max(dy.abs());
    let x=i64::from(target.0)+dx*radius/span-dy.signum()*offset;
    let y=i64::from(target.1)+dy*radius/span+dx.signum()*offset;
    Some((u16::try_from(x).ok()?,u16::try_from(y).ok()?))
}

/// Choose an exterior post on the home-facing side of the target. A post
/// across the cliff may look geometric but is invalid unless the ground
/// zone and visible weapon safety of an actual frontline unit permit it.
fn choose_rally(rules: &RuleSet, obs: &Observation<'_>,
    home: (u16,u16), target: (u16,u16), front: &[Unit],
) -> Option<(u16,u16)> {
    for radius in [18,22,26,14] {
        for offset in [0,4,-4,8,-8] {
            let Some(cell)=rally_candidate(home,target,radius,offset) else {continue;};
            if !obs.is_cell_in_playfield(cell.0,cell.1)
                || !obs.is_ground_walkable(cell.0,cell.1) {continue;}
            // MIN_FRONT is one. Short circuit on an actual legal member,
            // rather than counting an arbitrary prefix of 32 units.
            if front.iter().any(|unit|orders::reachable(rules,obs,unit.entity_id,cell)
                &&!tactics::unsafe_post(rules,obs,unit.entity_id,cell)
                &&tactics::lethal_approach(rules,obs,unit.entity_id,unit.cell,cell).is_none()){
                return Some(cell);
            }
        }
    }
    None
}

/// Interpolate along the actual rally-to-prize vector, not a diagonal
/// `signum` walk. Keep a perimeter offset; never pick the building's anchor.
/// A long rally leg must still reach a close *safe* exterior post.
fn approach_candidate(rally:(u16,u16),prize:(u16,u16),remaining:i64,offset:i64)
    ->Option<(u16,u16)> {
    let dx=i64::from(prize.0)-i64::from(rally.0);
    let dy=i64::from(prize.1)-i64::from(rally.1);
    let distance=dx.abs().max(dy.abs());
    if distance<=remaining {return None;}
    let steps=distance-remaining;
    let x=i64::from(rally.0)+dx*steps/distance-dy.signum()*offset;
    let y=i64::from(rally.1)+dy*steps/distance+dx.signum()*offset;
    Some((u16::try_from(x).ok()?,u16::try_from(y).ok()?))
}

/// A conservative exterior approach: connected terrain and actual known
/// exposure govern the choice. The first legal post is closest to the prize,
/// so a front cannot be stranded at a far-away 12-cell offset from its rally.
fn safe_approach(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    rally: (u16,u16), prize: (u16,u16),
) -> Option<(u16,u16)> {
    for remaining in [3,5,7,10,14,18,22] {
        for offset in [0,-2,2,-4,4] {
            let Some(post)=approach_candidate(rally,prize,remaining,offset) else {continue;};
            if obs.is_cell_in_playfield(post.0,post.1)
                && obs.is_ground_walkable(post.0,post.1)
                && orders::reachable(rules,obs,unit.entity_id,post)
                && !tactics::unsafe_post(rules,obs,unit.entity_id,post)
                && tactics::lethal_approach(rules,obs,unit.entity_id,
                    unit.cell,post).is_none()
            { return Some(post); }
        }
    }
    None
}
#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn oblique_approach_follows_the_real_vector_even_for_distant_rallies() {
        assert_eq!(rally_candidate((10,10),(30,13),18,0),Some((12,11)));
        assert_eq!(rally_candidate((20,20),(20,20),18,0),Some((38,20)));
        assert_eq!(approach_candidate((10,10),(30,13),5,0),Some((25,12)));
        assert_eq!(approach_candidate((10,10),(30,13),3,0),Some((27,12)));
        assert_eq!(approach_candidate((10,10),(30,13),21,0),None);
        assert_eq!(approach_candidate((0,0),(30,0),3,-4),None);
    }

    #[test]
    fn screen_deadline_is_refreshed_only_by_recorded_engineer_progress() {
        let mut op=Operation{prize:21,cell:(40,40),rally:(20,20),changed:100,
            progress:100,best_distance:BTreeMap::new(),threat_hp:BTreeMap::new(),
            stage:Stage::Screen,exit_reason:"not-yet-failed",front:BTreeSet::new(),
            rear:BTreeSet::new(),own_orders:BTreeMap::new()};
        let mut jobs=super::super::tasks::TaskLedger::new();
        jobs.claim(120,4,super::super::tasks::JobKind::Engineer,Some(21),
            Some((40,40)),(12,12));
        op.observe_screen_progress(&jobs);
        assert_eq!(op.progress,120);
        // Merely observing the same job much later cannot extend the lease.
        op.observe_screen_progress(&jobs);
        assert_eq!(op.progress,120);
    }

    #[test]
    fn long_range_mobile_fire_is_included_in_capture_clearance() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=ART\n[BuildingTypes]\n0=PRIZE\n\
             [ART]\nStrength=600\nSpeed=4\nArmor=heavy\nPrimary=Shell\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [PRIZE]\nStrength=800\nFoundation=1x1\nCapturable=yes\nArmor=concrete\n\
             [Shell]\nDamage=120\nROF=30\nRange=25\nWarhead=GeneralWH\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [GeneralWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).expect("clearance fixture rules");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0x282);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let prize=sim.spawn_object("PRIZE","Russians",20,20,255,&rules).unwrap();
        let artillery=sim.spawn_object("ART","Russians",43,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        // 23 cells away: outside the former 16-cell commander radius,
        // inside an actual 25-cell weapon envelope for the captured asset.
        assert!(operation_threats(&rules,&obs,prize,(20,20)).iter()
            .any(|e|e.entity_id==artillery));
    }

    #[test]
    fn a_goal_is_locked_to_one_prize_until_release() {
        let mut op = Operation {
            prize:21,cell:(40,40),rally:(22,40),changed:10,progress:10,
            best_distance:BTreeMap::new(),threat_hp:BTreeMap::new(),stage:Stage::Assemble,
            exit_reason:"not-yet-failed",front: [1,2,3].into_iter().collect(),
            rear: [4].into_iter().collect(), own_orders: BTreeMap::new(),
        };
        assert!(op.contains(1) && op.contains(4));
        assert!(!op.contains(10));
        op.move_to(Stage::Clear,20);
        assert_eq!(op.prize,21);
        assert_eq!(op.changed,20);
        // Re-reading the same tactical situation must not indefinitely
        // extend the clearance timeout.
        op.move_to(Stage::Clear,21);
        assert_eq!(op.changed,20);
        op.move_to(Stage::Screen,22);
        assert_eq!(op.prize,21);
    }
}
