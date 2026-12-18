//! Read-only task utilization receipts from existing owners.
//! No new scheduler, job journal, native command or enemy observation.
use std::collections::BTreeMap;
use serde::Serialize;
use serde_json::json;

use crate::sim::control::observation::Observation;
use crate::sim::intern::InternedId;
use super::{AssistBrain, tasks::JobEnd, tracked::TrackedKind};

#[derive(Default, Serialize)]
struct Counts {
    eligible: usize,
    native_target: usize,
    native_destination: usize,
    no_goal_parked_intent: usize,
    no_goal_other_intent: usize,
    no_goal_held: usize,
    no_goal_unclaimed: usize,
    front_assigned: usize,
    front_no_goal: usize,
}

#[derive(Clone, Copy)]
enum Activity {
    Target,
    Destination,
    ParkedIntent,
    OtherIntent,
    Held,
    Unclaimed,
}

impl Counts {
    fn record(&mut self, activity: Activity, front: bool) {
        self.eligible += 1;
        match activity {
            Activity::Target => self.native_target += 1,
            Activity::Destination => self.native_destination += 1,
            Activity::ParkedIntent => self.no_goal_parked_intent += 1,
            Activity::OtherIntent => self.no_goal_other_intent += 1,
            Activity::Held => self.no_goal_held += 1,
            Activity::Unclaimed => self.no_goal_unclaimed += 1,
        }
        if front {
            self.front_assigned += 1;
            if !matches!(activity, Activity::Target | Activity::Destination) {
                self.front_no_goal += 1;
            }
        }
    }
}

/// Observe the same availability projection used by the main-fist planner.
/// Target presence is not fire readiness, and a parked intent is not failure.
/// Destination objects count too, so a native visit is not called targetless.
pub(super) fn sample(brain: &AssistBrain, obs: &Observation<'_>) {
    let now = obs.tick();
    let squads = brain.squads.all();
    let mut main = Counts::default();
    let mut by_squad: Vec<Counts> = (0..squads.len()).map(|_| Counts::default()).collect();
    let mut unassigned = Counts::default();
    let mut multiple_memberships = 0usize;

    for unit in brain.census.units.iter().filter(|u| brain.census.main_available(u)) {
        let actor = unit.entity_id;
        let activity = if obs.attack_target(actor).is_some() {
            Activity::Target
        } else if obs.destination(actor).is_some() || obs.own_destination_object(actor).is_some() {
            Activity::Destination
        } else if let Some((kind, _)) = brain.tracked.live_intent(now, actor) {
            if matches!(kind, TrackedKind::Guard | TrackedKind::Deploy) {
                Activity::ParkedIntent
            } else {
                Activity::OtherIntent
            }
        } else if brain.tracked.held(now, actor) {
            Activity::Held
        } else {
            Activity::Unclaimed
        };
        let front = super::advance::ordinary::assigned_target(brain, actor).is_some();
        main.record(activity, front);
        let mut memberships = 0usize;
        for (squad, counts) in squads.iter().zip(by_squad.iter_mut()) {
            if squad.members.contains(&actor) {
                counts.record(activity, front);
                memberships += 1;
            }
        }
        if memberships == 0 {
            unassigned.record(activity, front);
        } else if memberships > 1 {
            multiple_memberships += 1;
        }
    }
    let squad_rows: Vec<_> = squads.iter().zip(by_squad.iter()).map(|(squad, counts)| json!({
        "role": format!("{:?}", squad.role),
        "state": format!("{:?}", squad.state),
        "want": squad.want,
        "members": squad.members.len(),
        "target": squad.target,
        "activity": counts,
    })).collect();
    let mut jobs_by_kind = BTreeMap::<String, usize>::new();
    let mut jobs_by_phase = BTreeMap::<String, usize>::new();
    let mut jobs = 0usize;
    for (_, job) in brain.tracked.tasks.entries() {
        jobs += 1;
        *jobs_by_kind.entry(format!("{:?}", job.kind)).or_default() += 1;
        *jobs_by_phase.entry(format!("{:?}", job.phase)).or_default() += 1;
    }
    log::info!("auto play: ap020_task_receipt {}", json!({
        "schema": 1, "event": "sample", "tick": now, "house_id": obs.house().index(),
        "forces_enabled": obs.forces_enabled(),
        "main": main, "squads": squad_rows, "no_squad": unassigned,
        "multiple_squad_memberships": multiple_memberships,
        "jobs": jobs, "jobs_by_kind": jobs_by_kind, "jobs_by_phase": jobs_by_phase,
    }));
}

/// The existing owner emits this before consuming the terminal observation.
/// This is not a proof of actor causality or a complete journal of releases.
pub(super) fn ended(house: InternedId, now: u64, end: JobEnd) {
    let job = end.job;
    log::info!("auto play: ap020_task_receipt {}", json!({
        "schema": 1, "event": "end", "tick": now, "house_id": house.index(),
        "actor": end.actor, "task_id": job.id.0, "kind": format!("{:?}", job.kind),
        "phase": format!("{:?}", job.phase), "reason": format!("{:?}", end.reason),
        "target": job.target, "cell": job.cell,
        "assigned_at": job.assigned_at, "last_progress": job.last_progress,
        "last_requested": job.last_requested, "refusals": job.refusals,
    }));
}
