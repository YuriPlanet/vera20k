//! Stable S1: one persistent objective for a conventional ground assault.
//!
//! The existing advance planner admits the attack once. While it is active,
//! its ordinary members do not run the old per-frame march/guard planner.
//! Native Attack owns the approach and weapon range. Local ready fire and
//! actual emergency extraction remain in the existing tactical/safety passes.
//! This is deliberately not a replacement for siege, capture or production.

use std::collections::BTreeSet;

use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::control::brain::Outbox;
use crate::sim::control::observation::{EnemyEntity, Engage, Observation};

use super::super::{AssistBrain, census::Unit, doctrine, orders, squads, tactics};
use super::super::tracked::TrackedKind;
use super::{cell_distance, fire_support, isolated_battery_approach, targets};

const REVIEW_FRAMES: u64 = 15;
const STALL_FRAMES: u64 = 900;
const RETRY_FRAMES: u64 = 450;

#[derive(Debug, Clone)]
struct Progress {
    best_hp: i32,
    best_distance: i32,
    last_at: u64,
}

impl Progress {
    fn new(now: u64, hp: i32, distance: i32) -> Self {
        Self { best_hp: hp, best_distance: distance, last_at: now }
    }

    fn sample(&mut self, now: u64, hp: i32, distance: i32) {
        // A retarget, a fresh command, repairs and back-and-forth walking
        // cannot manufacture progress. Only a new low-water mark can.
        if hp < self.best_hp || distance < self.best_distance {
            self.last_at = now;
        }
        self.best_hp = self.best_hp.min(hp);
        self.best_distance = self.best_distance.min(distance);
    }

    fn stalled(&self, now: u64) -> bool {
        now.saturating_sub(self.last_at) >= STALL_FRAMES
    }
}

#[derive(Debug, Clone)]
pub(in crate::sim::strategy::assist) struct Operation {
    target: EnemyEntity,
    members: BTreeSet<u64>,
    progress: Progress,
    mopping_up: bool,
}

pub(in crate::sim::strategy::assist) fn member(brain: &AssistBrain, actor: u64) -> bool {
    brain.ordinary_assault.as_ref().is_some_and(|op| op.members.contains(&actor))
}

pub(in crate::sim::strategy::assist) fn objective(brain: &AssistBrain) -> Option<u64> {
    brain.ordinary_assault.as_ref().map(|op| op.target.entity_id)
}

pub(super) fn chosen(brain: &AssistBrain) -> Option<targets::Chosen> {
    let op = brain.ordinary_assault.as_ref()?;
    Some(targets::Chosen {
        entity_id: op.target.entity_id,
        cell: op.target.cell,
        nearest: (op.target.entity_id, op.target.cell),
        mopping_up: op.mopping_up,
        local_contact: false,
    })
}

fn owns_primary(goal: Option<Goal>, target: u64) -> bool {
    goal == Some(Goal::Attack { target })
}

fn release_primary(brain: &mut AssistBrain, actor: u64, target: u64) {
    // Do not erase an engineer/service/retreat or player assignment that has
    // legitimately taken over the actor. Only our own primary is ours to end.
    if owns_primary(brain.tracked.primary_goal(actor), target) {
        brain.tracked.forget_primary(actor);
        brain.tracked.void(actor, TrackedKind::Attack);
    }
}

pub(super) fn end(brain: &mut AssistBrain, now: u64, reason: &str, retry: bool) {
    let Some(op) = brain.ordinary_assault.take() else { return; };
    let target = op.target.entity_id;
    if retry {
        brain.ordinary_retry_after = Some((target, now.saturating_add(RETRY_FRAMES)));
    }
    for actor in op.members.iter().copied() {
        release_primary(brain, actor, target);
    }
    log::info!("auto play: stable_s1_end tick={now} target={target} reason={reason} members={}",
        op.members.len());
}

fn in_fist(brain: &AssistBrain, actor: u64) -> bool {
    brain.squads.squad(squads::Role::Attack)
        .is_none_or(|team| team.members.contains(&actor))
}

fn permitted(brain: &AssistBrain, obs: &Observation<'_>) -> bool {
    obs.forces_enabled() && !brain.director.under_attack_now()
        && !brain.director.recovering_under_fire()
        && !brain.mobilization.active()
        && !brain.campaign.economy_resting()
        && !brain.campaign.holding_fist()
        && brain.campaign.preparation().is_none()
        && brain.siege_charge.is_none() && brain.blackout.is_none()
}

fn ordinary_unit(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    unit: &Unit) -> bool {
    let id = unit.entity_id;
    brain.census.main_available(unit) && in_fist(brain, id)
        && targets::ground_fighter(unit, rules, obs)
        && !unit.traits.deployer && !unit.traits.carries && !unit.traits.suicide
        && !unit.traits.scout && !unit.traits.captures
        && !brain.census.mobile_aa.contains(&id)
        && !obs.is_deployed(id)
        && obs.own_factory_handoff(rules, id).is_none()
        && doctrine::actor_duty(rules, obs, id) == Some(doctrine::Duty::Line)
        && fire_support::support_reach(rules, obs, unit) < 7
}

/// Leave the original high-risk handlers in charge of exceptional routes.
/// Do not remove the native legality gate or the final safety reviews.
fn exceptional_route(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    unit: &Unit, cell: (u16, u16)) -> bool {
    let id = unit.entity_id;
    (!tactics::psychic_immune(rules, obs, id)
        && tactics::controller_covering_path(rules, obs, unit.cell, cell).is_some())
        || isolated_battery_approach(rules, obs, id, unit.cell, cell).is_some()
        || tactics::lethal_approach(rules, obs, id, unit.cell, cell).is_some()
        || brain.census.enemies.iter().any(|enemy| {
            obs.is_cell_visible(enemy.cell.0, enemy.cell.1)
                && cell_distance(unit.cell, enemy.cell) <= 9
                && tactics::unfavourable_vehicle_duel(rules, obs, id, enemy.entity_id)
                && !tactics::armored_support(&brain.census, rules, obs, id,
                    enemy.entity_id, unit.cell)
        })
}

fn target_allowed(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    enemy: EnemyEntity) -> bool {
    obs.is_hostile(enemy.entity_id)
        && obs.object_type(rules, enemy.type_id).is_some_and(|ty|
            ty.category == ObjectCategory::Building
                && !super::super::siege_counter::dangerous_battery(rules, ty))
        && !obs.visible_enemy_invulnerable(enemy.entity_id)
        && !orders::reclamation_reserved(rules, obs, &brain.census, &brain.tracked, enemy)
}

/// Reconcile the actual roster before the tactical passes can borrow actors.
/// Later same-frame loans are checked again by execute(), after readiness.
pub(in crate::sim::strategy::assist) fn observe(
    brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
) {
    let Some(op) = brain.ordinary_assault.as_ref() else { return; };
    let now = obs.tick();
    let id = op.target.entity_id;
    if !permitted(brain, obs) {
        end(brain, now, "strategic-or-domain-interrupt", false);
        return;
    }
    // Do not read health, type or ownership of a fogged remembered target.
    let Some(enemy) = obs.visible_enemy_entities().find(|e| e.entity_id == id) else {
        end(brain, now, "target-no-longer-observed-hostile", false);
        return;
    };
    if !target_allowed(brain, rules, obs, enemy) {
        end(brain, now, "target-protected-or-exceptional", true);
        return;
    }
    let members: BTreeSet<_> = brain.census.units.iter()
        .filter(|u| op.members.contains(&u.entity_id)
            && brain.census.main_available(u) && in_fist(brain, u.entity_id)
            && !obs.is_deployed(u.entity_id))
        .map(|u| u.entity_id).collect();
    let removed: Vec<_> = op.members.difference(&members).copied().collect();
    let nearest = brain.census.units.iter().filter(|u| members.contains(&u.entity_id))
        .map(|u| cell_distance(u.cell, enemy.cell)).min();
    if members.is_empty() {
        end(brain, now, "no-available-members", true);
        return;
    }
    for actor in removed {
        release_primary(brain, actor, id);
    }
    let op = brain.ordinary_assault.as_mut().expect("active ordinary assault");
    op.target = enemy;
    op.members = members;
    if now % REVIEW_FRAMES == 0 {
        if let (Some(hp), Some(distance)) = (obs.health(id), nearest) {
            op.progress.sample(now, hp, distance);
            if now % 300 == 0 {
                log::info!("auto play: stable_s1_progress tick={now} target={id} members={} hp={hp} nearest={distance} last_progress={}",
                    op.members.len(), op.progress.last_at);
            }
        }
    }
    if op.progress.stalled(now) {
        // Bounded hand-back to the original planner, not an invented success.
        // Native safety and recovery still own any necessary physical retreat.
        end(brain, now, "no-observed-progress", true);
    }
}

/// Called only after the existing admission, support wait and battery gate.
/// The actual participating cohort must also pass the existing strength test.
pub(super) fn begin(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    target: &targets::Chosen, fighters: &[&Unit]) {
    let now = obs.tick();
    if brain.ordinary_assault.is_some() || !permitted(brain, obs)
        || target.entity_id == 0 || target.local_contact || now % REVIEW_FRAMES != 0
        || brain.ordinary_retry_after.is_some_and(|(id, until)|
            id == target.entity_id && now < until)
    { return; }
    let Some(enemy) = obs.visible_enemy_entities().find(|e| e.entity_id == target.entity_id)
        else { return; };
    if !target_allowed(brain, rules, obs, enemy) { return; }
    let Some(hp) = obs.health(enemy.entity_id) else { return; };
    let mut members = BTreeSet::new();
    let mut points = 0i32;
    let mut nearest = i32::MAX;
    for unit in fighters.iter().copied() {
        let id = unit.entity_id;
        if !ordinary_unit(brain, rules, obs, unit)
            || brain.tracked.live_intent(now, id).is_some_and(|(kind, _)| kind.temporary())
            || brain.tracked.pending_resume(now, id).is_some()
            || !targets::unit_target_reachable(&enemy, unit, rules, obs)
            || !orders::admits(rules, obs, id, &Goal::Attack { target: enemy.entity_id })
            || exceptional_route(brain, rules, obs, unit, enemy.cell)
        { continue; }
        members.insert(id);
        points = points.saturating_add(unit.points);
        nearest = nearest.min(cell_distance(unit.cell, enemy.cell));
    }
    if members.is_empty() || !squads::outguns(&brain.census, rules, obs, enemy.cell, points) {
        return;
    }
    for id in members.iter().copied() {
        // A new operation supersedes the *old ordinary* primary, but not a
        // live tactical override or reserved specialist (excluded above).
        if !owns_primary(brain.tracked.primary_goal(id), enemy.entity_id) {
            brain.tracked.forget_primary(id);
            brain.tracked.void(id, TrackedKind::Move);
            brain.tracked.void(id, TrackedKind::AttackMove);
            brain.tracked.void(id, TrackedKind::Attack);
            brain.tracked.void(id, TrackedKind::Guard);
        }
    }
    log::info!("auto play: stable_s1_begin tick={now} target={} cell={:?} members={} hp={hp}",
        enemy.entity_id, enemy.cell, members.len());
    brain.ordinary_assault = Some(Operation {
        target: enemy, members, progress: Progress::new(now, hp, nearest),
        mopping_up: target.mopping_up,
    });
}

/// The only ordinary advance issuer for these members. Native Attack closes
/// to its own legal range; never refresh a live attack or interrupt a real
/// local shot merely to restore the strategic objective. The existing
/// mission-resume pass may restore this same primary after a temporary move.
pub(super) fn execute(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>,
    out: &mut Outbox, fighters: &[&Unit]) -> usize {
    let Some(op) = brain.ordinary_assault.as_ref() else { return 0; };
    let enemy = op.target;
    let now = obs.tick();
    // A specialist may have reserved the target since the earlier observation.
    if !target_allowed(brain, rules, obs, enemy) {
        end(brain, now, "late-target-protection", true);
        return 0;
    }
    let mut active: Vec<_> = fighters.iter().copied()
        .filter(|u| op.members.contains(&u.entity_id)).collect();
    let still: BTreeSet<_> = active.iter().filter(|u|
        brain.census.main_available(u) && !obs.is_deployed(u.entity_id))
        .map(|u| u.entity_id).collect();
    let removed: Vec<_> = op.members.difference(&still).copied().collect();
    for actor in removed {
        release_primary(brain, actor, enemy.entity_id);
    }
    if let Some(op) = brain.ordinary_assault.as_mut() { op.members = still; }
    active.retain(|u| member(brain, u.entity_id));
    let len = active.len();
    if len == 0 {
        end(brain, now, "no-executable-members", true);
        return 0;
    }
    active.rotate_left((now as usize) % len);
    let mut issued = 0;
    for unit in active {
        let id = unit.entity_id;
        // Review hard exceptional routes at a staggered cadence, and always
        // before a fresh click. Release to the old specialist-aware path.
        let native_target = obs.attack_target(id);
        let standing = native_target == Some(enemy.entity_id);
        let local_fire = native_target.is_some_and(|target|
            obs.observed_object_cell(target).is_some() && obs.is_hostile(target)
                && !obs.visible_enemy_invulnerable(target)
                && obs.engage(rules, id, target) == Engage::Ready
                && obs.can_hurt(rules, id, target));
        let busy = out.ordered_this_frame(id)
            || brain.tracked.pending_resume(now, id).is_some()
            || brain.tracked.live_intent(now, id).is_some_and(|(kind, _)| kind.temporary());
        if (now % REVIEW_FRAMES == id % REVIEW_FRAMES
            || (!standing && !local_fire && !busy && issued < super::ADVANCE_ORDERS_PER_FRAME))
            && exceptional_route(brain, rules, obs, unit, enemy.cell)
        {
            release_primary(brain, id, enemy.entity_id);
            if let Some(op) = brain.ordinary_assault.as_mut() { op.members.remove(&id); }
            continue;
        }
        if standing || local_fire || busy || issued >= super::ADVANCE_ORDERS_PER_FRAME {
            continue;
        }
        if !targets::unit_target_reachable(&enemy, unit, rules, obs) {
            release_primary(brain, id, enemy.entity_id);
            if let Some(op) = brain.ordinary_assault.as_mut() { op.members.remove(&id); }
            continue;
        }
        if orders::issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            id, TrackedKind::Attack, Some(enemy.entity_id), Some(enemy.cell),
            Goal::Attack { target: enemy.entity_id })
        {
            issued += 1;
        }
    }
    if brain.ordinary_assault.as_ref().is_some_and(|op| op.members.is_empty()) {
        end(brain, now, "exceptional-or-unreachable-members", true);
    }
    issued
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn orders_and_oscillation_do_not_reset_progress() {
        let mut p = Progress::new(100, 500, 20);
        p.sample(200, 500, 21);
        p.sample(300, 500, 20);
        p.sample(400, 550, 20);
        assert_eq!(p.last_at, 100);
        assert!(!p.stalled(999));
        assert!(p.stalled(1000));
    }

    #[test]
    fn actual_approach_or_new_damage_extends_the_action() {
        let mut p = Progress::new(0, 500, 20);
        p.sample(800, 500, 19);
        assert!(!p.stalled(1000));
        p.sample(1500, 490, 19);
        assert!(!p.stalled(2000));
        assert!(p.stalled(2400));
    }

    #[test]
    fn release_is_scoped_to_the_actual_operation_primary() {
        assert!(owns_primary(Some(Goal::Attack { target: 7 }), 7));
        assert!(!owns_primary(Some(Goal::Attack { target: 8 }), 7));
        assert!(!owns_primary(Some(Goal::Move { cell: (5, 6) }), 7));
        assert!(!owns_primary(Some(Goal::Capture { target: 7 }), 7));
        assert!(!owns_primary(None, 7));
    }
}
