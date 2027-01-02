//! One owner per unit for this planning pass. The durable facts (trip,
//! raid target, conversion site or service ticket) stay with their planners.
//! Rebuild ownership from live facts so cancelled jobs cannot strand a unit.
use super::{ArmyState, Kind, Own, View, near_base};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Job {
    Raid,
    Service,
    Conversion,
    Recycling,
    Collection,
    Rescue,
}

#[derive(Default)]
pub(super) struct Jobs {
    owners: BTreeMap<u64, Job>,
    // A delivery still needs boarding, movement and unloading. Deny only
    // the trip to a repair station, without inventing a second owner.
    no_service: BTreeSet<u64>,
}

impl Jobs {
    pub(super) fn owner(&self, id: u64) -> Option<Job> {
        self.owners.get(&id).copied()
    }

    pub(super) fn accepts(&self, id: u64, job: Job) -> bool {
        (job != Job::Service || !self.no_service.contains(&id))
            && self.owner(id).is_none_or(|current| current == job)
    }

    pub(super) fn claim(&mut self, id: u64, job: Job) -> bool {
        self.accepts(id, job) && *self.owners.entry(id).or_insert(job) == job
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

    /// Derive service compatibility before reviewing old tickets. Refresh
    /// from live seats so an empty carrier is free on the next decision.
    pub(in super::super) fn service_policy(
        &mut self,
        sim: &super::Simulation,
        state: &ArmyState,
        view: &View,
        profiles: &super::Profiles,
    ) {
        let skip = &mut self.jobs.no_service;
        for ride in state.insertions.iter().filter(|r| r.released.is_none()) {
            skip.extend([ride.passenger, ride.carrier]);
        }
        if let Some(ride) = state.tech_ride {
            skip.extend([ride.engineer, ride.carrier]);
        }
        for u in &view.own {
            if u.docked || u.in_team || u.kind.building() {
                continue;
            }
            let committed =
                super::fighting_profile(profiles, u).is_some_and(|gun| gun.parasite || gun.expendable);
            // The combat snapshot omits passengers in closed transports.
            let cargo = u.passengers > 0 && sim.entities().get(u.id)
                .and_then(|e| e.passenger_role().cargo())
                .is_some_and(|hold| hold.passengers().iter().any(|&id| {
                    sim.entities().get(id).and_then(|e| profiles.get(e.type_ref()))
                        .is_some_and(|p| p.expendable)
                        || crate::sim::commander_bridge::friendly_charge(sim, view.owner, id)
                }));
            if committed
                || cargo
                || crate::sim::commander_bridge::friendly_charge(sim, view.owner, u.id)
            {
                skip.insert(u.id);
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
    for (id, job) in [(1, Raid), (2, Conversion), (3, Recycling), (4, Service), (5, Rescue)] {
        assert!(jobs.claim(id, job));
        for other in [Raid, Conversion, Recycling, Service, Rescue] {
            assert_eq!(jobs.accepts(id, other), job == other);
            assert_eq!(jobs.claim(id, other), job == other);
        }
        assert_eq!(jobs.owner(id), Some(job));
        assert!(Jobs::default().accepts(id, Service));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn service_is_incompatible_with_a_delivery_only_until_release() {
    use super::{
        ArmyState, Duty, Orders, Profiles,
        tests::{engineer_at, huts_view},
    };
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_state::{Insertion, TechRide};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=Bus\n1=Fuse\n2=Latch\n3=Spent\n\
         [Bus]\nStrength=200\nPassengers=1\nSpeed=7\nPrimary=Rifle\n\
         [Fuse]\nStrength=99\nSpeed=8\nPrimary=Blast\n\
         [Latch]\nStrength=99\nSpeed=8\nPrimary=Jump\n\
         [Spent]\nStrength=99\nSpeed=8\nPrimary=Rifle\n\
         [Blast]\nDamage=150\nRange=1\nSuicide=yes\nROF=10\nWarhead=Ord\nProjectile=Slug\n\
         [Rifle]\nDamage=150\nRange=1\nSuicide=no\nROF=10\nWarhead=Ord\nProjectile=Slug\n\
         [Jump]\nDamage=15\nRange=1\nROF=10\nWarhead=Attach\nProjectile=Slug\n\
         [Slug]\nAG=yes\n[Warheads]\n0=Ord\n1=Attach\n\
         [Ord]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Attach]\nParasite=yes\nVerses=0%,0%,0%,100%,100%,100%,0%,0%,0%,0%,0%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let bus = sim.spawn_object("Bus", "Americans", 18, 20, 0, &rules).unwrap();
    let bomb = sim.spawn_object("Fuse", "Americans", 19, 20, 0, &rules).unwrap();
    for loaded in [true, false] {
        sim.entities_mut_for_test().get_mut(bus).unwrap().passenger_role_mut_for_test()
            .cargo_mut().unwrap().set_passengers_for_test(if loaded { vec![bomb] } else { vec![] });
        let view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
        assert!(view.unit(bus).unwrap().cargo.is_empty());
        let mut o = Orders::new(owner, 1, 1);
        o.service_policy(&sim, &ArmyState::default(), &view, &profiles);
        o.start_tasks(&mut ArmyState::default(), &view, false);
        assert_eq!(o.available_for(bus, Duty::Service), !loaded);
    }
    let cars = ["Bus", "Fuse", "Latch", "Spent", "Bus"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| Own {
            type_id: sim.interner().get(name).unwrap(),
            kind: Kind::Vehicle,
            hp: 4,
            ..engineer_at(100 + i as u64, (20, 20))
        })
        .collect();
    let view = huts_view(90, cars, vec![]);
    let mut state = ArmyState {
        insertions: vec![Insertion {
            carrier: 100,
            passenger: 200,
            spy: true,
            ..Default::default()
        }],
        tech_ride: Some(TechRide {
            carrier: 104,
            engineer: 201,
            target: 888,
            since: 60,
            loaded: true,
            returning: false,
        }),
        ..Default::default()
    };
    for reserved in [true, false] {
        let mut o = Orders::new(view.owner, 1, 90);
        state.repair_queue.insert(100, (500, 80, (12, 12)));
        o.service_policy(&sim, &state, &view, &profiles);
        o.reconcile_jobs(&mut state);
        assert_eq!(state.repair_queue.contains_key(&100), !reserved);
        o.start_tasks(&mut state, &view, false);
        for i in [100, 104] {
            assert_eq!(o.available_for(i, Duty::Service), !reserved);
            assert!(o.available_for(i, Duty::Transport));
            assert!(o.available_for(i, Duty::Evade));
        }
        for i in [101, 102] {
            assert!(!o.available_for(i, Duty::Service), "{i}");
            assert!(o.available_for(i, Duty::Engage));
        }
        assert!(o.available_for(103, Duty::Service));
        state.insertions[0].released = Some(90);
        state.tech_ride = None;
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn delivery_drivers_ignore_retaliation_until_unloaded_even_between_orders() {
    use crate::sim::commander_state::{CommanderState, Insertion};
    let mut state = CommanderState::default();
    for (carrier, spy) in [(33, true), (12, false)] {
        state.army.insertions.push(Insertion {
            carrier, passenger: carrier + 1, spy, ..Default::default()
        });
        assert!(state.holds_vehicle(carrier));
        assert!(!state.holds_vehicle(carrier + 1));
    }
    state.army.insertions[0].boarded = true;
    assert_eq!(state.held_vehicles().collect::<Vec<_>>(), [12, 33]);
    state.army.insertions[0].released = Some(90);
    assert!(!state.holds_vehicle(33));
    assert_eq!(state.held_vehicles().collect::<Vec<_>>(), [12]);
    state.army.insertions.clear();
    assert!(state.held_vehicles().next().is_none());
}
