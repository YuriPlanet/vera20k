//! Match available foot soldiers and the barracks' active order to the
//! vehicle actually in the factory. A queued suggestion owns no troops.
use super::*;
use crate::sim::production::ProductionCategory;

pub(in super::super::super) struct Muster {
    pub car: InternedId,
    pub soldiers: Vec<u64>,
    pub room: i32,
    pub need: u8,
}

pub(in super::super::super) fn pending(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    tuning: &BrainTuning,
) -> Option<Muster> {
    if !tuning.next_gen || !tuning.fill_carriers || !tuning.crew_plan || state.mode == Mode::Retreat
    {
        return None;
    }
    let current = |category| {
        sim.production()
            .factories()
            .holders_insertion_ordered()
            .find_map(|(_, f)| {
                (f.owner() == view.owner && f.category() == category && !f.suspended())
                    .then(|| f.object().map(|o| o.type_id))
                    .flatten()
            })
    };
    let car = current(ProductionCategory::Vehicle)?;
    roster(
        sim,
        rules,
        profiles,
        view,
        state,
        tuning,
        car,
        current(ProductionCategory::Infantry),
    )
}

pub(in super::super) fn factory(
    sim: &Simulation,
    profiles: &Profiles,
    view: &View,
) -> Option<(u16, u16)> {
    view.own
        .iter()
        .filter(|b| {
            b.kind.building()
                && profiles.get(b.type_id).is_some_and(|p| {
                    p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
                        && !p.naval_factory
                })
        })
        .min_by_key(|b| {
            (
                !sim.production().is_primary_factory(b.id),
                distance_sq(b.cell, view.base_center),
                b.id,
            )
        })
        .map(|b| b.cell)
}

// Keep the soldiers available through the few ticks between payment and
// clearing the factory door. The engine still owns the vehicle's exit move.
pub(super) fn exiting(sim: &Simulation, view: &View, profiles: &Profiles, u: &Own) -> bool {
    u.docked
        && u.passengers == 0
        && at_home(view, profiles, u.cell)
        && profiles
            .get(u.type_id)
            .is_some_and(|p| carrier(p) && !p.no_manual_enter)
        && sim.entities().get(u.id).is_some_and(|e| {
            [e.seldom.tether.partner(), e.seldom.radio_contacts.slot(0)]
                .into_iter()
                .flatten()
                .filter_map(|id| view.unit(id))
                .any(|b| {
                    b.kind.building()
                        && profiles.get(b.type_id).is_some_and(|p| {
                            p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
                                && !p.naval_factory
                        })
                })
        })
}

#[allow(
    clippy::too_many_arguments,
    reason = "match only the current vehicle and infantry orders"
)]
pub(super) fn roster(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    tuning: &BrainTuning,
    car: InternedId,
    training: Option<InternedId>,
) -> Option<Muster> {
    let hull = profiles.get(car)?;
    if !carrier(hull) || hull.no_manual_enter {
        return None;
    }
    let mut plan = Muster {
        car,
        soldiers: Vec::new(),
        room: hull.passengers,
        need: requirements(profiles, view, car),
    };
    let site = factory(sim, profiles, view).unwrap_or(view.base_center);
    let mut ready = Vec::new();
    if let Some(id) = training {
        ready.push((id, None, 0));
    }
    for u in view.army().filter(|u| {
        u.kind == Kind::Infantry
            && !u.deployed
            && !u.docked
            && !u.deploy_transitioning
            && at_home(view, profiles, u.cell)
            && distance_sq(site, u.cell) <= BOARD_CELLS.pow(2)
            && !out_with_attack(state, u.id)
            && !state.boarding.contains_key(&u.id)
            && !insertion::reserved(state, u.id)
            && !state.trips.iter().any(|t| t.passengers.contains(&u.id))
            && !state.drops.iter().any(|d| d.passengers.contains(&u.id))
            && !matches!(u.mission, Some(MissionType::Enter | MissionType::Attack))
            && !state.guard.contains(&u.id)
            && Some(u.id) != state.scout
            && !c4_job(sim, view, profiles, tuning, u)
    }) {
        ready.push((u.type_id, Some(u.id), distance_sq(site, u.cell)));
    }
    ready.retain(|&(id, _, _)| {
        profiles.part(Part::Rider(car, id)).is_some() && tech_rides::accepts(sim, rules, car, id)
    });
    // The sort below takes all available complementary riders before
    // considering fillers. Only then ask what the barracks can supply.
    let mut reserved = None;
    while plan.room > 0 && !ready.is_empty() {
        let (at, _) = ready
            .iter()
            .enumerate()
            .min_by_key(|&(_, &(id, soldier, d))| {
                (role(profiles, car, id) & plan.need == 0, d, soldier)
            })?;
        let (id, soldier, _) = ready.swap_remove(at);
        let size = size(hull, profiles, id);
        if size > plan.room {
            continue;
        }
        let weapon = role(profiles, car, id);
        if plan.need != 0
            && weapon & plan.need == 0
            && plan.room - size
                < *reserved
                    .get_or_insert_with(|| core_space(sim, rules, profiles, view, car, plan.need))
        {
            continue;
        }
        plan.room -= size;
        let next = fill(plan.need, weapon);
        if next != plan.need {
            reserved = None;
            plan.need = next;
        }
        if let Some(soldier) = soldier {
            plan.soldiers.push(soldier);
        }
    }
    Some(plan)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_the_vehicle_being_built_reserves_riders_and_counts_the_current_infantry_order() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps = Profiles::new(sim.interner(), r);
    let key = |n| sim.interner().get(n).unwrap();
    let owner = key("Americans");
    let mut view = huts_view(
        1,
        vec![Own {
            kind: Kind::Infantry,
            type_id: key("E1"),
            ..engineer_at(5, (10, 11))
        }],
        vec![],
    );
    view.owner = owner;
    let (car, inf, other) = (key("BFRT"), key("GGI"), key("MTNK"));
    let tuning = BrainTuning {
        next_gen: true,
        fill_carriers: true,
        crew_plan: true,
        ..Default::default()
    };
    let check = |sim: &Simulation| pending(sim, r, &ps, &view, &ArmyState::default(), &tuning);
    assert!(check(&sim).is_none());
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, ProductionCategory::Vehicle, car, 1, 2000);
    assert!(check(&sim).is_none());
    sim.production_mut_for_test()
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Vehicle)
        .unwrap()
        .set_suspended_for_test(false);
    let first = check(&sim).unwrap();
    assert_eq!((first.room, first.need, first.soldiers), (4, 2, vec![5]));
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, ProductionCategory::Infantry, inf, 2, 400);
    sim.production_mut_for_test()
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Infantry)
        .unwrap()
        .set_suspended_for_test(false);
    let second = check(&sim).unwrap();
    assert_eq!((second.room, second.need, second.soldiers), (3, 0, vec![5]));
    let factories = sim.production_mut_for_test().factories_mut();
    factories.test_enqueue_kernel(owner, ProductionCategory::Vehicle, other, 3, 700);
    assert_eq!(check(&sim).unwrap().car, car);
}
