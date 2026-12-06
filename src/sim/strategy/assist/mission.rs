//! Recovery of interrupted strategic orders.
//!
//! Tactical passes run before this pass. They may recompute Dodge, Kite,
//! Engage, Avoid or Breach from the *current* battlefield. Only if none still
//! owns the actor does this module try the saved primary objective.
//! Never replay an old tactical coordinate: the shell or enemy has moved.

use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::control::brain::Outbox;
use crate::sim::control::observation::Observation;

use super::AssistBrain;
use super::census::{Census, Unit};
use super::tracked::{PausedMission, Tracker, TrackedKind, primary_kind};

/// Make room for native motion to settle without abandoning a useful order.
/// A truly stalled old detour is handed back to the strategic planner.
const STALE_OVERRIDE_FRAMES: u64 = 240;
/// Recovery is lower priority than fresh tactical decisions and must not use
/// all of L2's command budget when many units finish dodging together.
const RESUMES_PER_FRAME: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recovery {
    Wait,
    AlreadyRunning,
    Resume,
    Replan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanPath { Empty, Dense, Sparse, Fallback }

/// Cumulative per-brain receipt. No input to scheduling or goal selection.
#[derive(Debug, Default)]
pub(super) struct ResumeAudit {
    queries: u64,
    empty: u64,
    dense: u64,
    sparse: u64,
    fallback: u64,
    checks: u64,
    candidates: u64,
    proposed: u64,
    continuity_wait: u64,
    continuity_replan: u64,
    breach_wait: u64,
    p3_ordinary_retreat_wait: u64,
    p3_resume_retreat_wait: u64,
    p3_ordinary_native_wait: u64,
    p3_resume_native_wait: u64,
    p3_resume_native_replan: u64,
    p3_soft_fire_hold: u64,
}

impl ResumeAudit {
    fn query(&mut self, path: ScanPath, checks: usize, candidates: usize) {
        self.queries = self.queries.saturating_add(1);
        let counter = match path {
            ScanPath::Empty => &mut self.empty,
            ScanPath::Dense => &mut self.dense,
            ScanPath::Sparse => &mut self.sparse,
            ScanPath::Fallback => &mut self.fallback,
        };
        *counter = counter.saturating_add(1);
        self.checks = self.checks.saturating_add(checks as u64);
        self.candidates = self.candidates.saturating_add(candidates as u64);
    }

    /// Cumulative decision samples, not unique actors, native admissions,
    /// successful escapes, or shots. At most one small receipt per 600 ticks.
    pub(super) fn p3_report(&self,tick:u64) {
        log::info!("auto play: p3_continuity tick={tick} ordinary_retreat_wait={} resume_retreat_wait={} ordinary_native_wait={} resume_native_wait={} resume_native_replan={} soft_fire_hold={}",
            self.p3_ordinary_retreat_wait,self.p3_resume_retreat_wait,
            self.p3_ordinary_native_wait,self.p3_resume_native_wait,
            self.p3_resume_native_replan,self.p3_soft_fire_hold);
    }

    pub(super) fn report(&self, tick:u64, index:Option<bool>, continuity:Option<bool>) {
        let mode = |value| match value { Some(true) => "on", Some(false) => "off", None => "unset" };
        log::info!("auto play: ap020_resume_audit tick={} index={} continuity={} queries={} empty={} dense={} sparse={} fallback={} checks={} candidates={} proposed={} continuity_wait={} continuity_replan={} breach_wait={}",
            tick, mode(index), mode(continuity), self.queries, self.empty, self.dense,
            self.sparse, self.fallback, self.checks, self.candidates, self.proposed,
            self.continuity_wait, self.continuity_replan, self.breach_wait);
    }
}

/// A stale obstacle shot must not be replayed while the obstruction still
/// stands. The world owns whether the unit is still walking or shooting.
fn settle(
    now: u64,
    paused: PausedMission,
    current_cell: (u16, u16),
    destination: Option<(u16, u16)>,
    attack_target: Option<u64>,
    primary: Goal,
    still_blocked: bool,
) -> Recovery {
    let elapsed = now.saturating_sub(paused.at);
    let target_cell = match primary {
        Goal::Move { cell } | Goal::AttackMove { cell }
        | Goal::GuardAt { cell } | Goal::Harvest { cell } => Some(cell),
        _ => None,
    };
    if attack_target.is_some_and(|target| {
        matches!(primary, Goal::Attack { target: wanted } if wanted == target)
    }) {
        return Recovery::AlreadyRunning;
    }
    if let Goal::Move { cell } | Goal::AttackMove { cell } = primary {
        if current_cell == cell && attack_target.is_none() {
            // Already at the strategic waypoint: replaying AttackMove here
            // would restart native acquisition rather than make progress.
            return Recovery::AlreadyRunning;
        }
    }
    if destination.is_some_and(|cell| Some(cell) == target_cell) {
        return Recovery::AlreadyRunning;
    }
    if attack_target.is_some() {
        return if elapsed > STALE_OVERRIDE_FRAMES {
            Recovery::Replan
        } else {
            Recovery::Wait
        };
    }
    if paused.kind == TrackedKind::Breach && still_blocked {
        return if elapsed > STALE_OVERRIDE_FRAMES {
            Recovery::Replan
        } else {
            Recovery::Wait
        };
    }
    if let Some(destination) = destination {
        let arrived_at_tactical_cell = paused.cell == Some(current_cell);
        if destination == current_cell || arrived_at_tactical_cell {
            return Recovery::Resume;
        }
        return if elapsed > STALE_OVERRIDE_FRAMES {
            Recovery::Replan
        } else {
            Recovery::Wait
        };
    }
    Recovery::Resume
}

/// The legacy settlement only sees a cell destination and an entity fire
/// target. A native object destination or force-fire cell must not be
/// interpreted as an empty native mission merely because those projections
/// return None. Change only a would-be replay, not existing completion or
/// replan decisions, and reuse the existing bounded wait term.
fn respect_native_activity(
    recovery: Recovery, now: u64, paused: PausedMission,
    object_destination: Option<u64>, cell_fire: Option<(u16,u16)>,
) -> Recovery {
    if recovery != Recovery::Resume || (object_destination.is_none() && cell_fire.is_none()) {
        return recovery;
    }
    if now.saturating_sub(paused.at) > STALE_OVERRIDE_FRAMES {
        Recovery::Replan
    } else {
        Recovery::Wait
    }
}

/// Match the exact native force-fire cell to the saved breach, not a
/// different task's target. This is an observation of a held target, not
/// proof that a shot landed or that a wall was destroyed.
fn breach_cell_in_flight(now:u64, paused:PausedMission, target:Option<(u16,u16)>) -> bool {
    paused.kind == TrackedKind::Breach
        && now.saturating_sub(paused.at) < STALE_OVERRIDE_FRAMES
        && target.is_some() && target == paused.cell
}

fn step_in_flight(now:u64,paused:PausedMission,cell:(u16,u16),
    destination:Option<(u16,u16)>,target:Option<u64>)->bool {
    now.saturating_sub(paused.at)<STALE_OVERRIDE_FRAMES
        && (destination.is_some_and(|dest|dest!=cell && Some(dest)==paused.cell)
            || paused.kind==TrackedKind::Breach && target.is_some())
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u1_native_motion_not_short_intent_term_ends_the_step() {
    let paused=PausedMission{kind:TrackedKind::Dodge,cell:Some((12,10)),at:100,retries:0};
    assert!(step_in_flight(130,paused,(10,10),Some((12,10)),None));
    assert!(!step_in_flight(130,paused,(12,10),Some((12,10)),None));
    assert!(!step_in_flight(341,paused,(10,10),Some((12,10)),None));
    assert!(!step_in_flight(130,paused,(10,10),Some((40,40)),None));
}

/// The ordinary combat and ore owners share the same completion test for
/// temporary execution. A lease's short intent term is not proof of arrival.
/// The owner, rather than this helper, chooses the next strategic goal.
pub(super) fn owner_ready(brain:&mut AssistBrain,obs:&Observation<'_>,
    actor:u64,cell:(u16,u16))->bool {
    owner_ready_for(brain,obs,actor,cell,None)
}

/// Reuse the existing retreat deadline. Do not extend it on a read,
/// or infer arrival or native acceptance from an L3 request.
fn retreat_held(now:u64,deadline:Option<u64>)->bool {
    deadline.is_some_and(|until|now<until)
}

/// A newer observed native destination can still be in flight even when
/// the old tactical waypoint was reached. Object navigation and force-fire
/// cells are not represented by destination()/attack_target().
fn native_override_activity(current:(u16,u16),destination:Option<(u16,u16)>,
    object_destination:Option<u64>,cell_fire:Option<(u16,u16)>)->bool {
    destination.is_some_and(|p|p!=current)
        ||object_destination.is_some()||cell_fire.is_some()
}

/// Only change an old decision to replay; never revive a goal the existing
/// settlement already completed or abandoned. Keep its original age bound.
fn p3_settle_native(recovery:Recovery,now:u64,paused:PausedMission,active:bool)->Recovery {
    if recovery!=Recovery::Resume||!active{return recovery;}
    if now.saturating_sub(paused.at)>STALE_OVERRIDE_FRAMES{Recovery::Replan}
    else{Recovery::Wait}
}

/// The ordinary owner must honor the same return cooldown as micro. This
/// is deliberately not a new global Tracker priority, so specialist owners,
/// dodge, strike escape and safety review keep their existing authority.
pub(super) fn ordinary_ready(brain:&mut AssistBrain,obs:&Observation<'_>,
    actor:u64,cell:(u16,u16))->bool {
    if super::p3_continuity_enabled() {
        let now=obs.tick();
        if retreat_held(now,brain.avoid_retreat_until.get(&actor).copied()) {
            brain.resume_audit.p3_ordinary_retreat_wait=
                brain.resume_audit.p3_ordinary_retreat_wait.saturating_add(1);
            if brain.trace==Some(actor) {
                log::info!("auto play: p3_continuity_wait tick={now} actor={actor} reason=ordinary_retreat");
            }
            return false;
        }
        if let Some(paused)=brain.tracked.paused_override(actor) {
            if now.saturating_sub(paused.at)<=STALE_OVERRIDE_FRAMES
                &&native_override_activity(cell,obs.destination(actor),
                    obs.own_destination_object(actor),obs.attack_cell_target(actor)) {
                brain.resume_audit.p3_ordinary_native_wait=
                    brain.resume_audit.p3_ordinary_native_wait.saturating_add(1);
                if brain.trace==Some(actor) {
                    log::info!("auto play: p3_continuity_wait tick={now} actor={actor} reason=ordinary_native_activity");
                }
                return false;
            }
        }
    }
    owner_ready(brain,obs,actor,cell)
}

/// Do not reinterpret an explicit Move, Stop, Dodge, Kite, specialist
/// request or Attack cohort as a soft march. A Guard or AttackMove can
/// restart target acquisition; only its exact tracked ordinary proposal
/// is eligible for bounded suppression.
fn soft_fire_order(goal:Goal,kind:Option<TrackedKind>)->bool {
    matches!((goal,kind),
        (Goal::AttackMove{..},Some(TrackedKind::AttackMove))
        |(Goal::Guard|Goal::GuardAt{..},Some(TrackedKind::Guard)))
}

/// Protect a recently admitted, matching, currently fireable native attack
/// against an unrelated soft ordinary order. Ready means fireable reach,
/// NOT a confirmed hit. recent_native_attack's existing 45-tick bound
/// prevents a stale attack pointer from creating an indefinite new lease.
/// Final safety still evaluates the retained native goal and may replace it.
pub(super) fn review_soft_fire(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    use crate::sim::control::observation::Engage;
    use crate::sim::mission::MissionType;
    let now=obs.tick();
    let mut suppressed=std::collections::BTreeSet::new();
    for order in &out.orders {
        let id=order.actor;
        if !matches!(order.goal,Goal::AttackMove{..}|Goal::Guard|Goal::GuardAt{..})
            ||!super::advance::ordinary::member(brain,id)
            ||!brain.tracked.proposal_matches(now,id,order.goal)
            ||!soft_fire_order(order.goal,brain.tracked.recorded_kind_for(now,id,order.goal))
            ||brain.tracked.tasks.get(id).is_some()||brain.tracked.held(now,id)
            ||retreat_held(now,brain.avoid_retreat_until.get(&id).copied())
            ||out.attachments.iter().any(|a|a.actor==id)
        {continue;}
        let Some(u)=brain.census.unit(id)else{continue;};
        if !brain.census.main_available(u)||!u.controllable()||u.in_service()
            ||u.health_permille<=600||!u.traits.combat
            ||u.mission.known()!=Some(MissionType::Attack)
            ||obs.own_warp_in_progress(id)||obs.own_repair_service(rules,id)
            ||obs.out_of_ammo(id)
        {continue;}
        let Some(target)=obs.attack_target(id)else{continue;};
        if !brain.tracked.recent_native_attack(now,id,target)
            ||!obs.visible_enemy_contains(target)||!obs.is_hostile(target)
            ||!obs.health(target).is_some_and(|hp|hp>0)
            ||obs.engage(rules,id,target)!=Engage::Ready
            ||!obs.can_hurt(rules,id,target)
            ||!super::orders::admits(rules,obs,id,&Goal::Attack{target})
            ||super::advanced::protect_controlled_friend(brain,rules,obs,id,target)
        {continue;}
        suppressed.insert(id);
        if brain.trace==Some(id) {
            log::info!("auto play: p3_continuity_fire_hold tick={now} actor={id} target={target} soft={:?}",order.goal);
        }
    }
    if suppressed.is_empty(){return;}
    brain.resume_audit.p3_soft_fire_hold=
        brain.resume_audit.p3_soft_fire_hold.saturating_add(suppressed.len() as u64);
    // Preserve the journal until the existing final proposal reconciliation:
    // a removed L3 order is not an L2 refusal and never starts a new mission.
    out.review_retain_orders(|o|!suppressed.contains(&o.actor));
}

/// Same tactical settlement, but the named specialist may resume its own
/// ledger entry. This does not allow a different owner to bypass it.
pub(super) fn counter_ready(brain:&mut AssistBrain,obs:&Observation<'_>,
    actor:u64,cell:(u16,u16))->bool {
    owner_ready_for(brain,obs,actor,cell,Some(super::tasks::JobKind::Counter))
}

fn owner_ready_for(brain:&mut AssistBrain,obs:&Observation<'_>,actor:u64,cell:(u16,u16),
    owner:Option<super::tasks::JobKind>)->bool {
    let now=obs.tick();
    if brain.tracked.held(now,actor)
        ||brain.tracked.tasks.get(actor).is_some_and(|j|Some(j.kind)!=owner)
        || brain.tracked.live_intent(now,actor).is_some_and(|(kind,_)|
            kind.temporary() || matches!(kind,
                TrackedKind::Capture|TrackedKind::Enter|TrackedKind::Deploy))
    {return false;}
    let Some(paused)=brain.tracked.paused_override(actor) else{return true;};
    if step_in_flight(now,paused,cell,obs.destination(actor),obs.attack_target(actor)) {
        return false;
    }
    if super::mission_continuity_enabled()
        && breach_cell_in_flight(now,paused,obs.attack_cell_target(actor)) {
        brain.resume_audit.breach_wait = brain.resume_audit.breach_wait.saturating_add(1);
        return false;
    }
    brain.tracked.complete_resume(actor);
    true
}

/// Only a still-authorized, sensible strategic goal may be restored. A
/// vanished enemy, an occupied capture target or a depleted known ore cell is
/// reconsidered by the usual planning passes, not retried from stale memory.
fn valid_goal(
    brain: &AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    actor: u64,
    goal: Goal,
) -> bool {
    use super::orders;
    match goal {
        Goal::Attack { target } => obs.visible_enemy_contains(target)
            &&obs.health(target).is_some()
            && orders::admits(rules, obs, actor, &goal),
        Goal::Capture { target } => obs.observed_object_cell(target).is_some()
            &&obs.health(target).is_some()
            && !brain.tracked.claimed_by_other(
                obs.tick(), TrackedKind::Capture, target, actor,
            )
            && orders::admits(rules, obs, actor, &goal),
        Goal::Enter { target } => obs.observed_object_cell(target).is_some()
            &&obs.health(target).is_some()
            && orders::admits(rules, obs, actor, &goal),
        Goal::Grind { target } => obs.controlled_by_own_controller(actor)
            && obs.can_enter_grinder(rules, actor, target),
        Goal::Move { cell } | Goal::AttackMove { cell }
        | Goal::GuardAt { cell } => orders::on_map(cell, obs.map_extent())
            && orders::reachable(rules, obs, actor, cell),
        Goal::Harvest { cell } => brain.ore_known.contains_key(&cell)
            && orders::reachable(rules, obs, actor, cell)
            && (!obs.is_cell_visible(cell.0, cell.1)
                || obs.ore_cells(rules).contains(&cell)),
        Goal::Guard => true,
        _ => false,
    }
}

/// For sparse pauses, project the existing ledger through the census's
/// existing actor index. Restore census order before applying the original
/// rotation: BTreeMap actor-ID order is not the same scheduling contract.
/// Dense sets or inconsistent fixture indexes use the exact legacy scan.
fn query_resume_candidates(census:&Census, tracker:&Tracker, now:u64, sparse:bool)
    -> (Vec<Unit>, ScanPath, usize) {
    let paused_count = tracker.paused_count();
    // Exact fast path: pending_resume first requires an entry in paused.
    if paused_count == 0 { return (Vec::new(), ScanPath::Empty, 0); }
    let dense = || census.units.iter()
        .filter(|unit| tracker.pending_resume(now,unit.entity_id).is_some())
        .copied().collect::<Vec<_>>();
    // Conservative initial crossover, not a measured optimum.
    if !sparse || paused_count > census.units.len()/8
        || census.unit_index.len() != census.units.len() {
        return (dense(), ScanPath::Dense, census.units.len());
    }
    let mut ordered = Vec::with_capacity(paused_count);
    for (visited, actor) in tracker.paused_actors().enumerate() {
        if tracker.pending_resume(now,actor).is_none() { continue; }
        let fallback = || (dense(), ScanPath::Fallback,
            census.units.len().saturating_add(visited).saturating_add(1));
        let Some(&index) = census.unit_index.get(&actor) else { return fallback(); };
        let Some(unit) = census.units.get(index).filter(|u|u.entity_id==actor)
            else { return fallback(); };
        ordered.push((index,*unit));
    }
    ordered.sort_unstable_by_key(|(index,_)|*index);
    (ordered.into_iter().map(|(_,unit)|unit).collect(), ScanPath::Sparse, paused_count)
}

#[cfg(all(test,tests_sim_p_s))]
fn resume_candidates(census:&Census, tracker:&Tracker, now:u64, sparse:bool) -> Vec<Unit> {
    query_resume_candidates(census,tracker,now,sparse).0
}

/// After all tactical passes, restore at most a couple of strategic missions.
///
/// Any new tactical ask already in the Outbox wins. When a restore is accepted
/// by L3 it still requires L2 admission; `restore_requested` preserves the
/// suspended objective if L2 reports a refusal later in this frame.
pub(super) fn resume(
    brain: &mut AssistBrain,
    rules: &RuleSet,
    obs: &Observation<'_>,
    out: &mut Outbox,
) {
    let now = obs.tick();
    let (mut candidates, path, checks) = query_resume_candidates(&brain.census,&brain.tracked,now,
        super::resume_index_enabled());
    let audit = super::mission_audit_enabled();
    if audit { brain.resume_audit.query(path,checks,candidates.len()); }
    if !candidates.is_empty() {
        let len = candidates.len();
        candidates.rotate_left((now as usize) % len);
    }
    let mut sent = 0usize;
    for unit in candidates {
        if sent >= RESUMES_PER_FRAME {
            break;
        }
        let actor = unit.entity_id;
        if super::super_ops::owns_strike_actor(brain,actor)
            ||brain.safety.specialist_returning(actor)
            ||brain.specialist_waypoints.contains_key(&actor)
            ||brain.recon.sweeping(actor)||brain.maritime.tasks.contains_key(&actor)
            ||brain.asset_guards.contains_key(&actor)
            ||brain.specialist_shuttles.contains_key(&actor)
            ||brain.specialist_shuttles.values().any(|t|t.has_passenger(actor))
            ||super::advance::ordinary::member(brain,actor)
            ||brain.tracked.tasks.active(actor,super::tasks::JobKind::Counter)
            ||brain.tracked.tasks.active(actor,super::tasks::JobKind::Disarm){continue;}
        // The miner owner resumes its own expedition, not a stale Move
        // or Harvest from this legacy strategic restore pass.
        if super::orders::ore_truck(rules,obs,&unit) {continue;}
        let Some((goal, paused)) = brain.tracked.pending_resume(now, actor) else {
            continue;
        };
        // A player can change the fifth key between a primary command and
        // its tactical interruption. Never reassert control across that edge.
        if unit.hand || unit.traits.spawned || unit.traits.yard_maker {
            brain.tracked.forget_primary(actor);
            continue;
        }
        if !unit.orderable || unit.in_service() {
            // Boarding, repair, capture and limbo transfer ownership to the
            // native lifecycle. Resurrecting an old Move later would interrupt
            // that work or re-task a unit that is no longer on the map.
            brain.tracked.forget_primary(actor);
            continue;
        }
        if matches!(goal, Goal::Guard | Goal::GuardAt { .. })
            && matches!(unit.mission.known(),
                Some(crate::sim::mission::MissionType::Guard
                    | crate::sim::mission::MissionType::AreaGuard))
        {
            brain.tracked.complete_resume(actor);
            continue;
        }
        if matches!(goal, Goal::Harvest { .. })
            && unit.mission.known() == Some(crate::sim::mission::MissionType::Harvest)
        {
            brain.tracked.complete_resume(actor);
            continue;
        }
        if out.ordered_this_frame(actor) || obs.is_deployed(actor) {
            continue;
        }
        let p3_combat=super::p3_continuity_enabled() && unit.traits.combat
            && !unit.traits.engineer && super::census::ground_combatant(rules,obs,&unit);
        if p3_combat && retreat_held(now,brain.avoid_retreat_until.get(&actor).copied()) {
            brain.resume_audit.p3_resume_retreat_wait=
                brain.resume_audit.p3_resume_retreat_wait.saturating_add(1);
            if brain.trace==Some(actor) {
                log::info!("auto play: p3_continuity_wait tick={now} actor={actor} reason=resume_retreat");
            }
            continue;
        }
        // A newer tactical decision may still be executing in native after
        // its short Tracker term expired. Do not interrupt that travel.
        let blocked = paused.cell.is_some_and(|cell| {
            !obs.is_ground_walkable(cell.0, cell.1)
        });
        let recovery = settle(
            now, paused, unit.cell, obs.destination(actor),
            obs.attack_target(actor), goal, blocked,
        );
        let recovery=if p3_combat && recovery==Recovery::Resume {
            let result=p3_settle_native(recovery,now,paused,native_override_activity(
                unit.cell,obs.destination(actor),obs.own_destination_object(actor),
                obs.attack_cell_target(actor)));
            match result {
                Recovery::Wait=>brain.resume_audit.p3_resume_native_wait=
                    brain.resume_audit.p3_resume_native_wait.saturating_add(1),
                Recovery::Replan=>brain.resume_audit.p3_resume_native_replan=
                    brain.resume_audit.p3_resume_native_replan.saturating_add(1),
                _=>{},
            }
            if result!=Recovery::Resume && brain.trace==Some(actor) {
                log::info!("auto play: p3_continuity_wait tick={now} actor={actor} reason=resume_native result={result:?}");
            }
            result
        }else{recovery};
        let recovery = if super::mission_continuity_enabled() && recovery == Recovery::Resume {
            let result = respect_native_activity(recovery, now, paused,
                obs.own_destination_object(actor), obs.attack_cell_target(actor));
            match result {
                Recovery::Wait => brain.resume_audit.continuity_wait =
                    brain.resume_audit.continuity_wait.saturating_add(1),
                Recovery::Replan => brain.resume_audit.continuity_replan =
                    brain.resume_audit.continuity_replan.saturating_add(1),
                _ => {},
            }
            result
        } else { recovery };
        match recovery {
            Recovery::Wait => continue,
            Recovery::AlreadyRunning => {
                brain.tracked.complete_resume(actor);
                continue;
            }
            Recovery::Replan => {
                brain.tracked.forget_primary(actor);
                continue;
            }
            Recovery::Resume => {}
        }
        // A target that was useful before an emergency may no longer exist,
        // or may no longer be visible. Never send a remembered entity-id click
        // into the shroud. The existing planner can choose a new target.
        if !valid_goal(brain, rules, obs, actor, goal) {
            brain.tracked.forget_primary(actor);
            continue;
        }
        let Some(kind) = primary_kind(goal) else {
            brain.tracked.forget_primary(actor);
            continue;
        };
        let (target, cell) = match goal {
            Goal::Attack { target } | Goal::Capture { target }
            | Goal::Enter { target } | Goal::Grind { target } => (Some(target), None),
            Goal::Move { cell } | Goal::AttackMove { cell }
            | Goal::GuardAt { cell } | Goal::Harvest { cell } => (None, Some(cell)),
            Goal::Guard => (None, None),
            _ => continue,
        };
        if super::orders::issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            actor, kind, target, cell, goal,
        ) {
            brain.tracked.restore_requested(now, actor, goal, paused);
            sent += 1;
            if audit { brain.resume_audit.proposed = brain.resume_audit.proposed.saturating_add(1); }
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn paused(kind: TrackedKind, at: u64, cell: (u16, u16)) -> PausedMission {
        PausedMission { kind, at, cell: Some(cell), retries: 0 }
    }

    #[test]
    fn ap020_p3_retreat_deadline_is_finite_and_not_refreshed() {
        assert!(retreat_held(149,Some(150)));
        assert!(!retreat_held(150,Some(150)));
        assert!(!retreat_held(151,Some(150)));
        assert!(!retreat_held(10,None));
    }

    #[test]
    fn ap020_p3_new_native_leg_is_not_old_waypoint_completion() {
        let p=paused(TrackedKind::Dodge,100,(12,10));
        let goal=Goal::AttackMove{cell:(40,40)};
        let legacy=settle(130,p,(12,10),Some((14,10)),None,goal,false);
        assert_eq!(legacy,Recovery::Resume);
        assert!(native_override_activity((12,10),Some((14,10)),None,None));
        assert!(native_override_activity((12,10),None,Some(77),None));
        assert!(native_override_activity((12,10),None,None,Some((13,10))));
        assert!(!native_override_activity((12,10),Some((12,10)),None,None));
        assert_eq!(p3_settle_native(legacy,340,p,true),Recovery::Wait);
        assert_eq!(p3_settle_native(legacy,341,p,true),Recovery::Replan);
        assert_eq!(p3_settle_native(legacy,130,p,false),Recovery::Resume);
        for decision in [Recovery::Wait,Recovery::AlreadyRunning,Recovery::Replan] {
            assert_eq!(p3_settle_native(decision,341,p,true),decision);
        }
    }

    #[test]
    fn ap020_p3_only_soft_tracked_goals_can_yield_to_native_fire() {
        let cell=(11,12);
        assert!(soft_fire_order(Goal::AttackMove{cell},Some(TrackedKind::AttackMove)));
        assert!(soft_fire_order(Goal::GuardAt{cell},Some(TrackedKind::Guard)));
        assert!(soft_fire_order(Goal::Guard,Some(TrackedKind::Guard)));
        assert!(!soft_fire_order(Goal::Move{cell},Some(TrackedKind::Move)));
        assert!(!soft_fire_order(Goal::Move{cell},Some(TrackedKind::Dodge)));
        assert!(!soft_fire_order(Goal::Move{cell},Some(TrackedKind::Kite)));
        assert!(!soft_fire_order(Goal::Stop,Some(TrackedKind::Move)));
        assert!(!soft_fire_order(Goal::Attack{target:7},Some(TrackedKind::Attack)));
        assert!(!soft_fire_order(Goal::Guard,None));
        assert!(!soft_fire_order(Goal::Guard,Some(TrackedKind::Avoid)));
    }

    #[test]
    fn ap020_p1_resume_audit_counts_actual_query_paths() {
        let mut audit = ResumeAudit::default();
        audit.query(ScanPath::Empty,0,0);
        audit.query(ScanPath::Dense,48,3);
        audit.query(ScanPath::Sparse,4,3);
        audit.query(ScanPath::Fallback,51,3);
        assert_eq!((audit.queries,audit.empty,audit.dense,audit.sparse,audit.fallback),(4,1,1,1,1));
        assert_eq!((audit.checks,audit.candidates,audit.proposed),(103,9,0));
    }

    #[test]
    fn ap020_p1_resume_native_activity_is_not_idle() {
        let p = paused(TrackedKind::Dodge,100,(12,10));
        let goal = Goal::Move{cell:(40,40)};
        let legacy = settle(130,p,(12,10),None,None,goal,false);
        assert_eq!(legacy,Recovery::Resume);
        assert_eq!(respect_native_activity(legacy,130,p,Some(77),None),Recovery::Wait);
        assert_eq!(respect_native_activity(legacy,130,p,None,Some((13,10))),Recovery::Wait);
        assert_eq!(respect_native_activity(legacy,340,p,Some(77),None),Recovery::Wait);
        assert_eq!(respect_native_activity(legacy,341,p,Some(77),None),Recovery::Replan);
        assert_eq!(respect_native_activity(legacy,130,p,None,None),Recovery::Resume);
        for result in [Recovery::AlreadyRunning,Recovery::Wait,Recovery::Replan] {
            assert_eq!(respect_native_activity(result,341,p,Some(77),None),result);
        }
    }

    #[test]
    fn ap020_p1_resume_breach_cell_requires_exact_live_target() {
        let p = paused(TrackedKind::Breach,100,(14,10));
        assert!(breach_cell_in_flight(339,p,Some((14,10))));
        assert!(!breach_cell_in_flight(340,p,Some((14,10))));
        assert!(!breach_cell_in_flight(130,p,Some((15,10))));
        assert!(!breach_cell_in_flight(130,p,None));
        let p = paused(TrackedKind::Dodge,100,(14,10));
        assert!(!breach_cell_in_flight(130,p,Some((14,10))));
    }

    #[test]
    fn ap020_p1_sparse_resume_keeps_census_order_and_fallback() {
        use super::super::census::{Slot,Traits};
        use crate::sim::intern::InternedId;
        use crate::sim::mission::{MissionId,MissionType};
        let mut census = Census::default();
        let mut tracker = Tracker::new();
        // Deliberately non-monotonic actor IDs; index order is not ID order.
        for i in 0..48u64 {
            let actor = 1000-i;
            census.unit_index.insert(actor,census.units.len());
            census.units.push(Unit {
                entity_id:actor,type_id:InternedId::from_index(1),cell:(1,1),
                health_permille:1000,points:100,mission:MissionId::from_known(MissionType::Guard),
                orderable:true,hand:false,slot:Slot::Vehicle,tier:0,traits:Traits::default(),
            });
        }
        assert!(resume_candidates(&census,&tracker,200,true).is_empty());
        for actor in [998,981,970,960] {
            tracker.record_goal(10,actor,TrackedKind::Move,None,Some((40,40)),Goal::Move{cell:(40,40)});
            tracker.record(100,actor,TrackedKind::Dodge,None,Some((2,2)));
        }
        tracker.hold(970,300);
        let ids = |rows:Vec<Unit>| rows.into_iter().map(|u|u.entity_id).collect::<Vec<_>>();
        assert!(resume_candidates(&census,&tracker,101,true).is_empty());
        let dense = ids(resume_candidates(&census,&tracker,200,false));
        assert_eq!(dense,vec![998,981,960]);
        assert_eq!(ids(resume_candidates(&census,&tracker,200,true)),dense);
        let (rows,path,checks)=query_resume_candidates(&census,&tracker,200,true);
        assert_eq!((path,checks,rows.len()),(ScanPath::Sparse,4,3));
        let (rows,path,checks)=query_resume_candidates(&census,&tracker,200,false);
        assert_eq!((path,checks,rows.len()),(ScanPath::Dense,48,3));
        // Wrong index (same length), and then a missing index: both fall back.
        census.unit_index.insert(981,0);
        let (rows,path,checks)=query_resume_candidates(&census,&tracker,200,true);
        // BTreeMap ID order visits 960, 970, 981 before the full scan.
        assert_eq!((path,checks),(ScanPath::Fallback,51));
        assert_eq!(ids(rows),dense);
        census.unit_index.remove(&981);
        assert_eq!(ids(resume_candidates(&census,&tracker,200,true)),dense);
        tracker.release_scope(&std::collections::BTreeSet::from([998,981,970,960]));
        assert!(resume_candidates(&census,&tracker,200,true).is_empty());
    }

    #[test]
    fn a_dodge_move_must_finish_before_the_original_march_is_restored() {
        let original = Goal::AttackMove { cell: (40, 20) };
        let interruption = paused(TrackedKind::Dodge, 10, (12, 10));
        assert_eq!(
            settle(22, interruption, (11, 10), Some((12, 10)), None, original, false),
            Recovery::Wait
        );
        assert_eq!(
            settle(24, interruption, (12, 10), None, None, original, false),
            Recovery::Resume
        );
        assert_eq!(
            settle(30, interruption, (40, 20), None, None, original, false),
            Recovery::AlreadyRunning,
            "an already reached strategic waypoint is never clicked twice"
        );
    }

    #[test]
    fn a_destroyed_or_missing_capture_target_must_be_replanned() {
        let rules = RuleSet::from_ini(
            &crate::sim::arena_fixture::clear_ground_ini(""),
        ).expect("small synthetic rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        let owner = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, owner);
        let brain = AssistBrain::new(0xA17);
        assert!(!valid_goal(
            &brain, &rules, &obs, 7, Goal::Attack { target: 987_654 },
        ));
        assert!(!valid_goal(
            &brain, &rules, &obs, 7, Goal::Capture { target: 987_654 },
        ));
    }

    #[test]
    fn an_engagement_and_a_blocked_breach_prevent_stale_replay() {
        let original = Goal::AttackMove { cell: (40, 20) };
        let breach = paused(TrackedKind::Breach, 10, (14, 10));
        assert_eq!(
            settle(100, breach, (12, 10), None, None, original, true),
            Recovery::Wait
        );
        assert_eq!(
            settle(251, breach, (12, 10), None, None, original, true),
            Recovery::Replan
        );
        assert_eq!(
            settle(30, paused(TrackedKind::Kite, 10, (11, 11)),
                   (11, 11), None, Some(9), original, false),
            Recovery::Wait
        );
    }
}
