//! A spare vehicle can deliver an engineer to a distant tech building.
//! Reserve both units until the engineer actually leaves the passenger list.
use super::*;
use crate::sim::commander_state::TechRide;
type Cell = (u16, u16);

pub(crate) fn crosses(p: &Profile) -> bool {
    !p.no_manual_enter
        && p.passengers > 0
        && (p.flies
            || matches!(
                p.zone,
                MovementZone::Amphibious
                    | MovementZone::AmphibiousCrusher
                    | MovementZone::AmphibiousDestroyer
            ))
}

fn safe(view: &View, cell: Cell) -> bool {
    !view.contacts().any(|e| {
        (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
            && distance_sq(cell, e.cell) <= 100
    })
}

fn priority(sim: &Simulation, rules: &RuleSet, id: u64) -> Option<u8> {
    let site = sim
        .interner()
        .object_type(sim.entities().get(id)?.type_ref(), rules)?;
    if !site.needs_engineer {
        return None;
    }
    if [site.super_weapon.as_deref(), site.super_weapon2.as_deref()]
        .into_iter()
        .flatten()
        .chain(site.additional_super_weapons().iter().map(String::as_str))
        .any(|name| crate::sim::commander_bridge::commander_takes_paradrop(rules, name))
    {
        Some(0)
    } else if site.produce_cash_amount > 0 && site.produce_cash_delay > 0 {
        Some(1)
    } else {None}
}

pub(crate) fn needs_crossing(sim: &Simulation, rules: &RuleSet, view: &View, state: &ArmyState) -> bool {
    let Some(home) = infantry_reach_near(sim, view.base_center) else {
        return false;
    };
    view.tech.iter().any(|&(id, c)| {
        priority(sim, rules, id).is_some()
            && safe(view, c)
            && !hut_given_up(state, id, view.frame)
            && !reaches(sim, home, c, 3)
            && !view
                .own
                .iter()
                .any(|u| u.kind == Kind::Engineer && distance_sq(u.cell, c) < 100)
    })
}

fn landing(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    car: &Own,
    goal: Cell,
) -> Option<Cell> {
    let road = reach_of(sim, profiles, car);
    let flying = profiles.get(car.type_id)?.flies;
    // Stop on dry land from which a passenger can actually walk to the door.
    (3i16..=6)
        .flat_map(|r| {
            [
                (-r, 0),
                (0, -r),
                (r, 0),
                (0, r),
                (-r, -r),
                (r, r),
                (r, -r),
                (-r, r),
            ]
        })
        .filter_map(|(x, y)| Some((goal.0.checked_add_signed(x)?, goal.1.checked_add_signed(y)?)))
        .find(|&c| {
            (flying || road.is_some_and(|r| reaches(sim, r, c, 0)))
                && reach_at(sim, MovementZone::Normal, c).is_some_and(|r| reaches(sim, r, goal, 2))
                && !view
                    .own
                    .iter()
                    .any(|u| u.kind.building() && distance_sq(u.cell, c) <= 4)
                && safe(view, c)
        })
}

fn plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &Orders<'_>,
) -> Option<TechRide> {
    let mut best = None;
    for eng in view.own.iter().filter(|u| {
        u.kind == Kind::Engineer
            && !u.in_team
            && !u.docked
            && !orders.held(u.id)
            && !state.boarding.contains_key(&u.id)
            && !state.hut_trips.contains_key(&u.id)
            && u.mission != Some(MissionType::Capture)
    }) {
        let Some(foot) = reach_of(sim, profiles, eng) else {
            continue;
        };
        for &(id, c) in &view.tech {
            let walk = reaches(sim, foot, c, 3);
            let dist = distance_sq(eng.cell, c);
            let rank = priority(sim, rules, id);
            if (walk && dist < 35 * 35)
                || (!walk && rank.is_none())
                || !safe(view, c)
                || hut_given_up(state, id, view.frame)
                || state.hut_trips.values().any(|t| t.hut == id)
            {
                continue;
            }
            for car in view.own.iter().filter(|u| {
                matches!(u.kind, Kind::Vehicle | Kind::Transport)
                    && !u.in_team
                    && !u.docked
                    && u.passengers == 0
                    && !orders.held(u.id)
                    && !state.boarding.values().any(|&(to, _)| to == u.id)
                    && !state.trips.iter().any(|t| t.transport == u.id)
                    && !state.drops.iter().any(|d| d.lift == u.id)
                    && !state.wave.contains(&u.id)
                    && u.mission != Some(MissionType::Attack)
            }) {
                let Some(p) = profiles.get(car.type_id) else {
                    continue;
                };
                let pickup = distance_sq(eng.cell, car.cell);
                if p.no_manual_enter
                    || p.passengers < 1 || !fits(sim,rules,car,eng)
                    || (walk
                        && (pickup > 12 * 12
                            || p.flies || p.naval || p.speed <= 0))
                    || (!walk && (car.kind != Kind::Transport || !crosses(p)))
                    || landing(sim, view, profiles, car, c).is_none()
                {
                    continue;
                }
                let key = (walk, rank.unwrap_or(2), dist, pickup, car.id, eng.id, id);
                if best.is_none_or(|(k, _)| key < k) {
                    best = Some((
                        key,
                        TechRide {
                            carrier: car.id,
                            engineer: eng.id,
                            target: id,
                            since: view.frame,
                            loaded: false,
                        },
                    ));
                }
            }
        }
    }
    best.map(|(_, r)| r)
}

pub(super) fn dispatch(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let Some(mut ride) = state
        .tech_ride
        .take()
        .or_else(|| plan(sim, rules, view, profiles, state, orders))
    else {
        return;
    };
    let Some(car) = view.unit(ride.carrier).filter(|c| !c.in_team) else {
        return;
    };
    if view.frame.saturating_sub(ride.since) > 2400 {
        if ride.loaded
            && reach_at(sim, MovementZone::Normal, car.cell).is_some()
            && !orders.held(car.id)
        {
            orders.unload(car.id);
            orders.hold(car.id);
        }
        return;
    }
    if orders.held(car.id) || orders.held(ride.engineer) {
        state.tech_ride = Some(ride);
        return;
    }
    let loaded = sim
        .entities()
        .get(car.id)
        .and_then(|e| e.passenger_role().cargo())
        .is_some_and(|cargo| cargo.passengers().contains(&ride.engineer));
    let goal = view
        .tech
        .iter()
        .find(|t| t.0 == ride.target)
        .map(|t| t.1)
        .filter(|&c| safe(view, c) && view.frame.saturating_sub(ride.since) < 1800);
    if loaded {
        // Count the sailing budget from pickup, not from the approach.
        if !ride.loaded {
            ride.loaded = true;
            ride.since = view.frame;
        }
        let dest = goal.and_then(|c| landing(sim, view, profiles, car, c));
        // A contested door or landing cell can disappear for a few
        // observations. Keep the passenger aboard at a safe pickup point
        // instead of immediately unloading and boarding the same pair.
        if dest.is_none() && view.frame.saturating_sub(ride.since) < 300
            && safe(view, car.cell)
        {
            // Holding a reservation alone does not cancel an outbound move.
            if car.mission == Some(MissionType::Move) {
                orders.push([Command::Stop { entity_id: car.id }]);
                state.orders.remove(&car.id);
            }
            orders.hold(car.id);
            state.tech_ride = Some(ride);
            return;
        }
        let point = dest
            .or_else(|| landing(sim, view, profiles, car, view.base_center))
            .unwrap_or(view.base_center);
        let ashore = reach_at(sim, MovementZone::Normal, car.cell)
            .is_some_and(|r| reaches(sim, r, goal.filter(|_| dest.is_some()).unwrap_or(point), 3));
        if distance_sq(car.cell, point) <= 4 && ashore {
            orders.unload(car.id);
        } else {
            orders.move_to(state, &[car], point);
        }
    } else if let Some(eng) = view
        .unit(ride.engineer)
        .filter(|e| !e.in_team && !orders.held(e.id))
    {
        if ride.loaded {
            if goal.is_some() {
                orders.capture(state, eng, ride.target);
                orders.hold(eng.id);
            }
            orders.move_to(state, &[car], view.base_center);
            orders.hold(car.id);
            return;
        }
        let boarding = eng.mission == Some(MissionType::Enter)
            && state.orders.get(&eng.id).is_some_and(|o| o.kind == ENTER && o.target == car.id);
        if car.passengers > 0 || view.frame.saturating_sub(ride.since) > 450 {
            if boarding {
                orders.push([Command::Stop { entity_id: eng.id }]);
                state.orders.remove(&eng.id);
                orders.hold(eng.id);
            }
            return;
        }
        if goal.is_none() {
            // The enter order can finish after the destination disappears.
            // Keep the pair reserved until the passenger list catches up.
            if boarding {
                orders.hold(eng.id);
                orders.hold(car.id);
                state.tech_ride = Some(ride);
            }
            return;
        }
        if distance_sq(eng.cell, car.cell) > 25 || !ground_connected(sim, car.cell, eng.cell) {
            orders.move_to(state, &[car], eng.cell);
        } else {
            orders.enter(state, &[eng], car.id);
        }
        orders.hold(eng.id);
    } else {
        return;
    }
    orders.hold(car.id);
    state.tech_ride = Some(ride);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn remote_engineer_rides_cross_water_or_use_spare_ground_carriers() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini("[Water]\nFloat=100%\n[BuildingTypes]\n0=CAOILD\n[CAOILD]\nProduceCashAmount=10\nProduceCashDelay=30\nNeedsEngineer=yes\nStrength=1000\n[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nSize=1\nEngineer=yes\nStrength=60\nSpeed=4\n[VehicleTypes]\n0=FERRY\n1=FV\n2=HTK\n3=LIFT\n4=TINY\n[TINY]\nStrength=100\nSpeed=9\nPassengers=2\nSizeLimit=0.5\n[FERRY]\nStrength=300\nPassengers=12\nSizeLimit=6\nMovementZone=Amphibious\nSpeedType=Hover\nSpeed=7\n[FV]\nSizeLimit=1\nStrength=200\nPassengers=1\nSpeed=10\n[HTK]\nSizeLimit=1\nStrength=200\nPassengers=5\nSpeed=9\n[LIFT]\nSizeLimit=1\nStrength=200\nPassengers=5\nSpeed=10\nConsideredAircraft=yes\nJumpJet=yes\nMovementZone=Fly\n")).unwrap();
    for (name, island) in [
        ("FERRY", true),
        ("LIFT", true),
        ("FV", false),
        ("HTK", false),
    ] {
        let mut sim = rival_arena_with_size(&rules, 2, 64);
        if island {
            flood(&mut sim, &rules, 64, (0..64).map(|y| (32, y)));
        }
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let eng = sim
            .spawn_object("ENGINEER", "Russians", 12, 30, 0, &rules)
            .unwrap();
        sim.spawn_object("TINY", "Russians", 13, 30, 0, &rules)
            .unwrap();
        let car = sim
            .spawn_object(name, "Russians", 14, 30, 0, &rules)
            .unwrap();
        let oil = sim
            .spawn_object("CAOILD", "Americans", 52, 30, 0, &rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        view.tech = vec![(oil, (52, 30))];
        view.base_center = (12, 30);
        let mut state = ArmyState::default();
        assert_eq!(needs_crossing(&sim, &rules, &view, &state), island);
        let step = |sim: &Simulation, view: &View, state: &mut ArmyState| {
            let mut orders = Orders::new(owner, 100, 100);
            dispatch(sim, &rules, view, &profiles, state, &mut orders);
            orders
                .into_groups()
                .into_iter()
                .flatten()
                .map(|e| e.payload)
                .collect::<Vec<_>>()
        };
        let first = step(&sim, &view, &mut state);
        assert_eq!(
            state.tech_ride.as_ref().map(|r| r.carrier),
            Some(car),
            "skip incompatible transport"
        );
        assert!(
            state.tech_ride.is_some(),
            "{name} {first:?} {:?}",
            view.unit(car).map(|u| (
                u.kind,
                u.docked,
                profiles
                    .get(u.type_id)
                    .map(|p| (p.flies, p.passengers, p.no_manual_enter))
            ))
        );
        assert_eq!(state.orders[&eng].target, car);
        let planned = std::mem::take(&mut view.tech);
        view.own.iter_mut().find(|u| u.id == eng).unwrap().mission = Some(MissionType::Enter);
        let mut entering = Orders::new(owner, 100, 100);
        dispatch(&sim, &rules, &view, &profiles, &mut state, &mut entering);
        assert!(entering.held(eng) && entering.held(car));
        assert!(state.tech_ride.is_some_and(|r| !r.loaded));
        view.tech = planned;
        sim.entities_mut_for_test()
            .get_mut(car)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![eng]);
        let mut busy = Orders::new(owner, 100, 100);
        busy.hold(car);
        dispatch(&sim, &rules, &view, &profiles, &mut state, &mut busy);
        assert!(state.tech_ride.is_some());
        let sites = std::mem::take(&mut view.tech);
        let pickup = view.frame;
        assert!(step(&sim, &view, &mut state).is_empty());
        assert!(state.tech_ride.is_some_and(|r| r.loaded));
        view.frame = pickup + 120;
        assert!(step(&sim, &view, &mut state).is_empty());
        let mut expired = state.clone();
        view.frame = pickup + 300;
        assert!(!step(&sim, &view, &mut expired).is_empty());
        view.frame = pickup + 150;
        view.tech = sites;
        let next = step(&sim, &view, &mut state);
        let Command::Move {
            target_rx,
            target_ry,
            ..
        } = next[0]
        else {
            panic!("{next:?}")
        };
        assert!(target_rx > 32);
        let sites = std::mem::take(&mut view.tech);
        view.own.iter_mut().find(|u| u.id == car).unwrap().mission = Some(MissionType::Move);
        assert!(matches!(step(&sim, &view, &mut state)[0],
            Command::Stop { entity_id } if entity_id == car));
        assert!(!state.orders.contains_key(&car));
        view.tech = sites;
        assert!(matches!(step(&sim, &view, &mut state)[0], Command::Move { .. }));

        view.own.iter_mut().find(|u| u.id == car).unwrap().cell = (target_rx, target_ry);
        assert!(matches!(
            step(&sim, &view, &mut state)[0],
            Command::UnloadPassengers { .. }
        ));
        sim.entities_mut_for_test()
            .get_mut(car)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![]);
        view.own.iter_mut().find(|u| u.id == eng).unwrap().cell = (target_rx, target_ry);
        step(&sim, &view, &mut state);
        assert_eq!(state.orders[&eng].target, oil);
        assert!(state.tech_ride.is_none());
    }
}

fn fits(sim: &Simulation, rules: &RuleSet, carrier: &Own, passenger: &Own) -> bool {
    use crate::sim::passenger::PassengerCargo;
    let Some(car) = sim.interner().object_type(carrier.type_id, rules) else {
        return false;
    };
    let Some(unit) = sim.interner().object_type(passenger.type_id, rules) else {
        return false;
    };
    if rules.ares_form() {
        if !car
            .techno_combat()
            .movement()
            .passenger_allowed(unit.category, &unit.id)
        {
            return false;
        }
        if !car.ares_passengers_by_size {
            return PassengerCargo::size_within_limit(unit.size, car.size_limit);
        }
    }
    PassengerCargo::size_fits_transport(0, unit.size, car.passengers, car.size_limit)
}
