//! One owner per unit for this planning pass. The durable facts (trip,
//! raid target, conversion site or service ticket) stay with their planners.
//! Rebuild ownership from live facts so cancelled jobs cannot strand a unit.
use super::{ArmyState, Kind, Own, View, near_base};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Job {
    Raid,
    Service,
    Conversion,
    Power,
    Recycling,
    Curtain,
    Warp,
    Rescue,
}

#[derive(Default)]
pub(super) struct Jobs(BTreeMap<u64, Job>);

impl Jobs {
    pub(super) fn owner(&self, id: u64) -> Option<Job> {
        self.0.get(&id).copied()
    }

    pub(super) fn accepts(&self, id: u64, job: Job) -> bool {
        self.owner(id).is_none_or(|current| current == job)
    }

    pub(super) fn claim(&mut self, id: u64, job: Job) -> bool {
        *self.0.entry(id).or_insert(job) == job
    }
}

impl super::Orders<'_> {
    pub(in super::super) fn begin_jobs(&mut self, state: &ArmyState, view: &View) {
        for &id in state.raiders.keys() {
            if let Some(u) = view.unit(id)
                && u.kind == Kind::Vehicle && u.hp > 0 && !u.docked && !u.in_team
                && !near_base(view, u.cell)
            {
                self.jobs.claim(id, Job::Raid);
            }
        }
    }

    // Early planners also hide dedicated units from the legacy army view.
    // This changes the local snapshot only, never the engine's team.
    pub(super) fn dedicate(&mut self, u: &mut Own, job: Job) {
        if self.jobs.claim(u.id, job) {
            self.hold(u.id);
            u.in_team = true;
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_job_can_renew_but_cannot_steal_another_units_assignment() {
    use Job::*;
    let mut jobs = Jobs::default();
    for (id, job) in [
        (1, Raid),
        (2, Conversion),
        (3, Power),
        (4, Recycling),
        (5, Service),
        (6, Rescue),
    ] {
        assert!(jobs.claim(id, job));
        for other in [Raid, Conversion, Power, Recycling, Service, Rescue] {
            assert_eq!(jobs.accepts(id, other), job == other);
            assert_eq!(jobs.claim(id, other), job == other);
        }
        assert_eq!(jobs.owner(id), Some(job));
        assert!(Jobs::default().accepts(id, Service));
    }
}
