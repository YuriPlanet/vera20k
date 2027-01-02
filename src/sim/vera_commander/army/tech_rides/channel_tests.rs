//! An engineer can be two cells from a tech site and still need a ride.
use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena};
use crate::sim::commander_state::CommanderState;

fn channel() -> (Simulation, RuleSet, InternedId, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=WORKER\n[VehicleTypes]\n0=FERRY\n1=VAN\n2=PATROL\n[PATROL]\nStrength=80\nSpeed=6\nPrimary=Gun\n[Gun]\nRange=6\nDamage=20\nROF=20\nWarhead=AP\nProjectile=Slug\n[Slug]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BuildingTypes]\n0=HALL\n1=PUMP\n\
         [HALL]\nFactory=InfantryType\nStrength=600\nCost=500\nOwner=Americans,Russians\nSight=20\nTechLevel=1\n\
         [PUMP]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\nProduceCashAmount=20\nProduceCashDelay=30\n\
         [WORKER]\nEngineer=yes\nStrength=75\nSpeed=4\nSize=1\nCost=500\nOwner=Americans,Russians\nPrerequisite=HALL\nTechLevel=1\n\
         [VAN]\nPassengers=1\nSizeLimit=1\nMovementZone=Normal\nSpeed=7\nStrength=200\n[FERRY]\nPassengers=8\nSizeLimit=4\nMovementZone=Amphibious\nSpeedType=Hover\nSpeed=7\nStrength=300\n",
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

fn returning(name: &str) -> (Simulation, RuleSet, Profiles, View, ArmyState, u64) {
    let (mut sim, rules, owner, pump) = channel();
    let engineer = sim
        .spawn_object("WORKER", "Russians", 16, 12, 0, &rules)
        .unwrap();
    let ferry = sim
        .spawn_object(name, "Russians", 15, 11, 0, &rules)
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
    let state = ArmyState {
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
    (sim, rules, profiles, view, state, ferry)
}

#[test]
fn a_returning_shuttle_unloads_on_the_home_bank() {
    let (sim, rules, profiles, mut view, mut state, ferry) = returning("FERRY");
    view.frame = 2500;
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

#[test]
fn a_ground_carrier_cut_off_from_home_releases_its_passenger_on_safe_land() {
    let (mut sim, rules, profiles, mut view, mut state, van) = returning("VAN");
    let unload = Command::UnloadPassengers { transport_id: van };
    view.frame = 2300;
    assert!(!ride(&sim, &rules, &profiles, &view, &mut state).contains(&unload));
    view.frame = 2500;
    view.seen.push(Seen {
        id: 999,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: sim.interner().get("VAN").unwrap(),
        kind: Kind::Vehicle,
        cell: (16, 11),
        hp: 100,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    assert!(!ride(&sim, &rules, &profiles, &view, &mut state.clone()).contains(&unload));
    view.seen.pop();
    assert_eq!(
        ride(&sim, &rules, &profiles, &view, &mut state),
        [unload.clone()]
    );
    // If the door stayed blocked, wait for the ramp and then try another
    // spot on this bank. Keep the passenger reserved until it steps out.
    view.frame += 299;
    assert!(ride(&sim, &rules, &profiles, &view, &mut state).is_empty());
    view.frame += 1;
    let orders = ride(&sim, &rules, &profiles, &view, &mut state);
    let [
        Command::Move {
            entity_id,
            target_rx: x,
            target_ry: y,
        },
    ] = orders.as_slice()
    else {
        panic!("expected a second landing, got {orders:?}");
    };
    assert_eq!(*entity_id, van);
    assert!(*x > 14 && distance_sq((*x, *y), (15, 11)) > 4);
    view.own.iter_mut().find(|u| u.id == van).unwrap().cell = (*x, *y);
    view.frame += 30;
    assert_eq!(ride(&sim, &rules, &profiles, &view, &mut state), [unload]);
    assert!(state.tech_ride.is_some());
    sim.entities_mut_for_test()
        .get_mut(van)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![]);
    view.frame += 30;
    let orders = ride(&sim, &rules, &profiles, &view, &mut state);
    assert!(state.tech_ride.is_none());
    assert!(
        !orders
            .iter()
            .any(|o| matches!(o, Command::CaptureBuilding { .. }))
    );
}

#[test]
fn a_stranded_carrier_retries_the_only_safe_exit_after_the_ramp_clears() {
    let (mut sim, rules, profiles, mut view, mut state, van) = returning("VAN");
    // The carrier stands on a three by three patch with no second
    // disembarkation site. An obstruction can still move off the ramp.
    flood(
        &mut sim,
        &rules,
        32,
        (0..32)
            .map(|y| (14, y))
            .chain((9..=13).map(|y| (18, y)))
            .chain((15..18).flat_map(|x| [(x, 9), (x, 13)])),
    );
    let unload = Command::UnloadPassengers { transport_id: van };
    view.frame = 2500;
    assert_eq!(
        ride(&sim, &rules, &profiles, &view, &mut state),
        [unload.clone()]
    );
    view.own.iter_mut().find(|u| u.id == van).unwrap().mission = Some(MissionType::Unload);
    view.frame += 300;
    assert!(ride(&sim, &rules, &profiles, &view, &mut state).is_empty());
    view.own.iter_mut().find(|u| u.id == van).unwrap().mission = Some(MissionType::Guard);
    view.frame += 30;
    assert_eq!(ride(&sim, &rules, &profiles, &view, &mut state), [unload]);
    view.frame += 30;
    assert!(ride(&sim, &rules, &profiles, &view, &mut state).is_empty());
}

#[test]
fn a_cancelled_pickup_can_unload_before_driving_to_the_yard_center() {
    let (sim, rules, profiles, mut view, mut state, van) = returning("VAN");
    view.frame = 300;
    view.base_center = (8,14);
    view.own.iter_mut().find(|u| u.id == van).unwrap().cell = (10,12);
    assert_eq!(ride(&sim, &rules, &profiles, &view, &mut state),
        [Command::UnloadPassengers {transport_id:van}]);
}

#[test]
fn an_unarmed_passing_carrier_does_not_cover_the_door() {
    let (sim, rules, owner, _) = channel();
    let ps = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &ps, owner, false, false).unwrap();
    view.seen.push(Seen {
        id: 999,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: sim.interner().get("VAN").unwrap(),
        kind: Kind::Vehicle,
        cell: (18, 14),
        hp: 100,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    assert!(approach_open(&view, &ps, (20,14), (15,14), true));
    view.seen.last_mut().unwrap().cargo.push(sim.interner().get("WORKER").unwrap());
    assert!(!approach_open(&view, &ps, (20,14), (15,14), true));
}

#[test]
fn a_short_ground_drop_survives_one_passing_patrol_but_not_crossfire_or_a_channel() {
    let (sim, rules, ps, mut view, mut state, van) = returning("VAN");
    let ride_state = state.tech_ride.as_mut().unwrap();
    ride_state.returning = false;
    let target = (21, 11);
    view.tech = vec![(ride_state.target, target)];
    let owner = sim.interner().get("Americans").unwrap();
    let other = Seen {
        owner,
        id: 999,
        kind: Kind::Vehicle,
        type_id: sim.interner().get("VAN").unwrap(),
        hp: 200,
        cell: (21, 16),
        cargo: vec![sim.interner().get("WORKER").unwrap()],
        on_bridge: false,
        invulnerable: false,
    };
    view.own.iter_mut().find(|u| u.id == van).unwrap().hp = 1;
    view.seen.push(other.clone());
    assert!(!approach_open(&view, &ps, target, target, false));
    let car = view.unit(van).unwrap();
    assert!(finish_delivery(&sim, &view, &ps, car, target).is_some());
    assert_eq!(finish_delivery(&sim, &view, &ps, car, (12, 11)), None);
    let mut guarded = View::read(&sim, &rules, &ps, view.owner, false, false).unwrap();
    guarded.seen.push(other.clone());
    let gun = guarded.seen.last_mut().unwrap();
    gun.type_id = sim.interner().get("PATROL").unwrap();
    gun.cell = (18, 15);
    gun.cargo.clear();
    assert!(finish_delivery(&sim, &guarded, &ps, car, target).is_none());
    let healthy = Own { hp: 200, ..car.clone() };
    assert!(finish_delivery(&sim, &guarded, &ps, &healthy, target).is_some());
    let mut more = state.clone();
    let sent = ride(&sim, &rules, &ps, &view, &mut state);
    assert!(!sent.is_empty());
    assert!(!state.tech_ride.unwrap().returning);
    view.seen.push(Seen { id: 1000, ..other });
    view.frame = 600;
    ride(&sim, &rules, &ps, &view, &mut more);
    assert!(more.tech_ride.unwrap().returning);
}
