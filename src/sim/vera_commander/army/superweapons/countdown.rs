//! Claim the final raid before local defense, repair and dispersal run.
//! Membership is rebuilt from the live charge, never stored in a save.
use super::*;
use crate::sim::vera_commander::army::jobs::Job;

pub(super) const FINAL_APPROACH: i32 = 1800;

pub(in crate::sim::vera_commander) fn claim(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &mut Orders<'_>,
) {
    if state.warp_plan.is_none() {
        return;
    }
    claim_for(
        sim,
        view,
        profiles,
        state,
        orders,
        sphere_eta(sim, rules, view.owner),
    );
}

pub(super) fn claim_for(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &mut Orders<'_>,
    eta: Option<i32>,
) {
    if state.mode == Mode::Retreat
        || !state
            .warp_plan
            .is_some_and(|p| p.net > 0 && p.striker.is_some())
        || !eta.is_some_and(|left| left <= FINAL_APPROACH)
    {
        return;
    }
    let mut candidates: Vec<_> = view
        .army()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && u.hp > 0
                && !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && !u.invulnerable
                && !u.on_bridge
                && profiles.get(u.type_id).is_some_and(|p| p.chrono_striker)
                && distance_sq(u.cell, view.base_center) <= 32 * 32
                && !state.boarding.contains_key(&u.id)
                && !state.raiders.contains_key(&u.id)
                && !state.trips.iter().any(|t| t.passengers.contains(&u.id))
                && !out_with_attack(state, u.id)
                && !relocation::in_transit(sim, u.id)
                && orders.jobs.accepts(u.id, Job::Warp)
        })
        .collect();
    candidates.sort_by_key(|u| {
        let staged = state
            .orders
            .get(&u.id)
            .is_some_and(|o| grid::warp_slot(o, view.frame));
        (!staged, u.id)
    });
    for u in candidates.into_iter().take(9) {
        orders.jobs.claim(u.id, Job::Warp);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn countdown_owns_raw_orders_until_the_planning_pass_ends() {
    let owner = InternedId::from_index(0);
    let mut orders = Orders::new(owner, 0, 0);
    assert!(orders.jobs.claim(1, Job::Warp));
    assert!(orders.held(1));
    assert!(!orders.jobs.claim(1, Job::Service));
    orders.push([
        Command::Stop { entity_id: 1 },
        Command::Stop { entity_id: 2 },
    ]);
    assert_eq!(orders.groups()[0].len(), 1);
    assert_eq!(orders.groups()[0][0].payload.ordered_object(), Some(2));
    orders.direct_warp(|o| {
        assert!(!o.held(1));
        o.push([Command::Move {
            entity_id: 1,
            target_rx: 2,
            target_ry: 3,
        }]);
    });
    orders.push([Command::Stop { entity_id: 1 }]);
    assert_eq!(orders.groups().len(), 2);
    assert!(orders.held(1));
    assert!(!Orders::new(owner, 1, 1).held(1));
}
