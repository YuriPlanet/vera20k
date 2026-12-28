//! An engineer can be two cells from a tech site and still need a ride.
use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena};
use crate::sim::commander_state::CommanderState;

fn channel() -> (Simulation, RuleSet, InternedId, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=WORKER\n[VehicleTypes]\n0=FERRY\n\
         [BuildingTypes]\n0=HALL\n1=PUMP\n\
         [HALL]\nFactory=InfantryType\nStrength=600\nCost=500\nOwner=Americans,Russians\nSight=20\nTechLevel=1\n\
         [PUMP]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\nProduceCashAmount=20\nProduceCashDelay=30\n\
         [WORKER]\nEngineer=yes\nStrength=75\nSpeed=4\nSize=1\nCost=500\nOwner=Americans,Russians\nPrerequisite=HALL\nTechLevel=1\n\
         [FERRY]\nPassengers=8\nSizeLimit=4\nMovementZone=Amphibious\nSpeedType=Hover\nSpeed=7\nStrength=300\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 91);
    flood(&mut sim, &rules, 32, (0..32).map(|y| (14, y)));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &rules, 0, 0);
    house.economy_mut().add_credits(1000);
    crate::sim::commander_bridge::fixtures::set_base_center(house, (10, 14));
    sim.spawn_object("HALL", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let pump = sim
        .spawn_object("PUMP", "Americans", 15, 14, 0, &rules)
        .unwrap();
    (sim, rules, owner, pump)
}

#[test]
fn a_tech_site_across_one_cell_of_water_needs_a_carrier() {
    let (mut sim, rules, owner, _) = channel();
    let profiles = Profiles::new(sim.interner(), &rules);
    let wants_engineer = |sim: &Simulation| {
        let tuning = BrainTuning {
            smart_macro: true,
            infantry_credits: 5000,
            ..Default::default()
        };
        let mut brain = CommanderState::default();
        super::super::super::think(
            sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut brain,
            Dice::new(1),
            true,
        );
        brain.plan.infantry.contains(&0)
    };
    // No means of crossing or of building a transport.
    assert!(!wants_engineer(&sim));
    sim.spawn_object("PUMP", "Americans", 10, 19, 0, &rules)
        .unwrap();
    assert!(wants_engineer(&sim));
}

fn ride(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    state: &mut ArmyState,
) -> Vec<Command> {
    let mut orders = Orders::new(view.owner, 1, view.frame);
    manage_tech_ride(sim, rules, view, profiles, state, &mut orders);
    orders
        .into_groups()
        .into_iter()
        .flatten()
        .map(|e| e.payload)
        .collect()
}

#[test]
fn a_ferry_takes_the_engineer_to_the_bank_with_the_derrick() {
    let (mut sim, rules, owner, pump) = channel();
    let engineer = sim
        .spawn_object("WORKER", "Russians", 12, 14, 0, &rules)
        .unwrap();
    let ferry = sim
        .spawn_object("FERRY", "Russians", 11, 14, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.tech = vec![(pump, (15, 14))];
    view.base_center = (10, 14);
    let mut state = ArmyState::default();
    assert!(needs_crossing(&sim, &rules, &view, &state));
    ride(&sim, &rules, &profiles, &view, &mut state);
    assert_eq!(
        state.tech_ride.map(|r| (r.engineer, r.carrier, r.target)),
        Some((engineer, ferry, pump))
    );
    assert_eq!(state.orders[&engineer].kind, ENTER);
    sim.entities_mut_for_test()
        .get_mut(ferry)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![engineer]);
    view.frame += 30;
    let orders = ride(&sim, &rules, &profiles, &view, &mut state);
    let [
        Command::Move {
            entity_id,
            target_rx: x,
            target_ry: y,
        },
    ] = orders.as_slice()
    else {
        panic!("expected a ferry crossing, got {orders:?}")
    };
    assert_eq!(*entity_id, ferry);
    assert!(*x > 14);
    // Within the arrival tolerance, but still on the wrong bank.
    let across = (13, *y);
    assert!(distance_sq(across, (*x, *y)) <= 4);
    view.own.iter_mut().find(|u| u.id == ferry).unwrap().cell = across;
    view.frame += 30;
    assert!(
        !ride(&sim, &rules, &profiles, &view, &mut state)
            .iter()
            .any(|c| matches!(c, Command::UnloadPassengers { .. }))
    );
    view.own.iter_mut().find(|u| u.id == ferry).unwrap().cell = (*x, *y);
    view.frame += 30;
    assert_eq!(
        ride(&sim, &rules, &profiles, &view, &mut state),
        [Command::UnloadPassengers {
            transport_id: ferry
        }]
    );
    sim.entities_mut_for_test()
        .get_mut(ferry)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![]);
    let mut failed = state.clone();
    assert!(
        !ride(&sim, &rules, &profiles, &view, &mut failed)
            .iter()
            .any(|c| matches!(c, Command::CaptureBuilding { .. }))
    );
    view.own.iter_mut().find(|u| u.id == engineer).unwrap().cell = (*x, *y);
    assert!(!needs_crossing(&sim, &rules, &view, &ArmyState::default()));
    assert!(
        ride(&sim, &rules, &profiles, &view, &mut state).contains(&Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: pump
        })
    );
}

#[test]
fn walking_engineers_claim_only_tech_on_their_bank() {
    let (mut sim, rules, owner, pump) = channel();
    let engineer = sim
        .spawn_object("WORKER", "Russians", 12, 14, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.tech = vec![(pump, (15, 14))];
    view.base_center = (10, 14);
    let walk = |view: &View| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(owner, 1, view.frame);
        bridges::engineers(
            &sim,
            &rules,
            &profiles,
            view,
            &BrainTuning::default(),
            &mut state,
            &mut orders,
            None,
            None,
            &reach::Mends::default(),
            &mut vec![],
        );
        state.hut_trips.get(&engineer).map(|trip| trip.hut)
    };
    assert_eq!(walk(&view), None);
    view.own.iter_mut().find(|u| u.id == engineer).unwrap().cell = (16, 14);
    assert_eq!(walk(&view), Some(pump));
}

#[test]
fn a_returning_shuttle_unloads_on_the_home_bank() {
    let (mut sim, rules, owner, pump) = channel();
    let engineer = sim
        .spawn_object("WORKER", "Russians", 16, 12, 0, &rules)
        .unwrap();
    let ferry = sim
        .spawn_object("FERRY", "Russians", 15, 11, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    sim.entities_mut_for_test()
        .get_mut(ferry)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![engineer]);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.base_center = (13, 14);
    let mut state = ArmyState {
        tech_ride: Some(TechRide {
            engineer,
            carrier: ferry,
            target: pump,
            returning: true,
            loaded: true,
            since: 0,
        }),
        ..Default::default()
    };
    let orders = ride(&sim, &rules, &profiles, &view, &mut state);
    let [
        Command::Move {
            entity_id,
            target_rx: x,
            target_ry: y,
        },
    ] = orders.as_slice()
    else {
        panic!("expected a move to the home bank, got {orders:?}");
    };
    assert_eq!(*entity_id, ferry);
    assert!(*x < 14);
    view.own.iter_mut().find(|u| u.id == ferry).unwrap().cell = (*x, *y);
    view.frame += 30;
    assert_eq!(
        ride(&sim, &rules, &profiles, &view, &mut state),
        [Command::UnloadPassengers {
            transport_id: ferry
        }]
    );
}
