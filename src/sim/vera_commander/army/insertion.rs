//! Small raids use ordinary boarding, movement, unloading and capture commands.
use super::*;
use crate::sim::commander_state::Insertion;
use crate::sim::production::can_sell_building;
type Cell = (u16, u16);

fn prize(sim: &Simulation, rules: &RuleSet, profiles: &Profiles, e: &Seen) -> bool {
    e.kind.building()
        && !e.invulnerable
        && sim
            .interner()
            .object_type(e.type_id, rules)
            .is_some_and(|ty| ty.capturable)
        && profiles.get(e.type_id).is_some_and(|p| {
            !p.capturable_tech
                && !p.bridge_hut
                && (p.construction_yard
                    || p.factory.is_some()
                    || p.refinery
                    || p.is_tech_building
                    || p.cost >= 1500)
        })
}

fn carrier(profiles: &Profiles, u: &Own, spy: bool) -> bool {
    !u.docked && !u.in_team && u.passengers == 0 && profiles.get(u.type_id).is_some_and(|p|
        p.passengers > 0 && !p.no_manual_enter && !p.naval && p.speed > 0
            && if p.flies { spy && !p.airport_bound } else { !spy || p.gunner || p.passengers == 1 })
}

pub(crate) fn opportunity(sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles) -> bool {
    v.own.iter().any(|u| {
        carrier(p, u, false)
            && distance_sq(u.cell, v.base_center) <= 20 * 20
            && v.seen
                .iter()
                .any(|e| prize(sim, rules, p, e) && unit_reaches(sim, p, u, e.cell, 4))
    })
}

pub(super) fn can_fly(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    rider: &Own,
    id: u64,
) -> bool {
    v.contact(id).is_some_and(|target| {
        v.own.iter().any(|u| {
            carrier(p, u, true)
                && fits(sim, rules, u, rider)
                && p.get(u.type_id).is_some_and(|ty| ty.flies)
                && distance_sq(u.cell, rider.cell) <= 18 * 18
                && !s.drops.iter().any(|d| d.lift == u.id)
                && !s.insertions.iter().any(|r| r.carrier == u.id)
                && approach(sim, v, p, u, target, true).is_some()
        })
    })
}

fn approach(
    sim: &Simulation,
    v: &View,
    p: &Profiles,
    u: &Own,
    e: &Seen,
    air: bool,
) -> Option<Cell> {
    let reach = (!air).then(|| reach_of(sim, p, u)).flatten();
    let infantry = infantry_reach_near(sim, e.cell)?;
    let mut best = None;
    for radius in if air { 10..=18 } else { 2..=5 } {
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            let at = (
                e.cell.0.saturating_add_signed(dx * radius),
                e.cell.1.saturating_add_signed(dy * radius),
            );
            if at.0 >= v.map_size.0
                || at.1 >= v.map_size.1
                || !reaches(sim, infantry, at, 0)
                || (!air && !reach.is_some_and(|r| reaches(sim, r, at, 0)))
            {
                continue;
            }
            if air
                && v.contacts().any(|enemy| {
                    p.get(enemy.type_id).is_some_and(|g| {
                        (g.hits_air()
                            && distance_to_way_sq(enemy.cell, u.cell, at)
                                <= (g.air_range.clamp(1, 64) + 3).pow(2))
                            || (g.ground_range > 0
                                && distance_sq(enemy.cell, at)
                                    <= (g.ground_range.min(64) + 2).pow(2))
                            || (g.detect_disguise
                                && distance_to_way_sq(enemy.cell, at, e.cell) <= 81)
                    })
                })
            {
                continue;
            }
            let key = (distance_sq(e.cell, at), distance_sq(u.cell, at), at);
            if best.is_none_or(|old| key < old) {
                best = Some(key);
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, _, at)| at)
}

#[allow(
    clippy::too_many_arguments,
    reason = "coordinate the existing orders and route survey"
)]
pub(super) fn run(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    dangers: Option<&Dangers>,
    s: &mut ArmyState,
    o: &mut Orders<'_>,
    free: &[&Own],
    launch: bool,
) {
    let frame = v.frame;
    let mut raids = std::mem::take(&mut s.insertions);
    if launch && frame >= s.insertion_retry && s.mode != Mode::Retreat {
        for rider in &v.own {
            if raids.len() >= 3 {
                break;
            }
            let spy = rider.disguised_as_enemy && p.get(rider.type_id).is_some_and(|t| t.spy);
            if !(spy || rider.kind == Kind::Engineer)
                || rider.in_team
                || rider.docked
                || o.held(rider.id)
                || s.hut_trips.contains_key(&rider.id)
                || s.boarding.contains_key(&rider.id)
                || raids.iter().any(|r| r.passenger == rider.id)
                || (!spy
                    && (rider.mission == Some(MissionType::Capture)
                        || !v.tech.is_empty()
                            && !v
                                .tech
                                .iter()
                                .all(|(_, at)| distance_sq(*at, rider.cell) > 30 * 30)))
            {
                continue;
            }
            let target = v
                .seen
                .iter()
                .filter(|e| {
                    !raids.iter().any(|r| r.target == e.id)
                        && distance_sq(e.cell, rider.cell) > 15 * 15
                        && if spy {
                            s.spy_goals.get(&rider.id) == Some(&e.id)
                        } else {
                            prize(sim, rules, p, e)
                        }
                })
                .max_by_key(|e| (building_worth(p, e.type_id), std::cmp::Reverse(e.id)));
            let Some(e) = target else { continue };
            let ride = v
                .own
                .iter()
                .filter(|u| {
                    carrier(p, u, spy)
                        && fits(sim, rules, u, rider)
                        && !o.held(u.id)
                        && !out_with_attack(s, u.id)
                        && !raids.iter().any(|r| r.carrier == u.id)
                        && distance_sq(rider.cell, u.cell) <= 18 * 18
                        && !s.boarding.values().any(|&(id, _)| id == u.id)
                        && !s.drops.iter().any(|d| d.lift == u.id)
                        && p.get(u.type_id).is_some_and(|t| {
                            !t.no_manual_enter
                                && t.passengers > 0
                                && (t.flies || free.iter().any(|x| x.id == u.id))
                                && approach(sim, v, p, u, e, t.flies).is_some()
                        })
                })
                .min_by_key(|u| (distance_sq(rider.cell, u.cell), u.id));
            if let Some(u) = ride {
                raids.push(Insertion {
                    passenger: rider.id,
                    carrier: u.id,
                    target: e.id,
                    spy,
                    since: frame,
                    ..Default::default()
                });
            }
        }
    }
    let waiting = raids
        .iter()
        .any(|r| !r.boarded && frame.saturating_sub(r.since) < 180);
    for mut r in raids {
        let age = frame.saturating_sub(r.since);
        if age > 3000 && r.released.is_none() {
            if let Some(u) = v.unit(r.carrier)
                && u.passengers > 0
            {
                if distance_sq(u.cell, v.base_center) <= 64 {
                    o.unload(u.id);
                } else {
                    o.move_to(s, &[u], v.base_center);
                }
            }
            continue;
        }
        let rider = v.unit(r.passenger);
        if let Some(t) = r.released {
            if !r.spy && v.unit(r.target).is_some_and(|b| b.kind.building()) {
                if can_sell_building(sim, rules, r.target) {
                    o.push([Command::SellBuilding {
                        entity_id: r.target,
                    }]);
                } else if frame.saturating_sub(t) < 300 {
                    s.insertions.push(r);
                }
                continue;
            }
            if frame.saturating_sub(t) < 600 && !r.spy && v.contact(r.target).is_some() {
                if let Some(w) = rider {
                    o.capture(s, w, r.target);
                    o.hold(w.id);
                }
                s.insertions.push(r);
            }
            continue;
        }
        let Some(u) = v.unit(r.carrier) else {
            continue;
        };
        let aboard = sim
            .entities()
            .get(r.passenger)
            .is_some_and(|e| e.passenger_role().inside_transport_id() == Some(u.id));
        if r.boarded && !aboard {
            if rider.is_some() {
                o.move_to(s, &[u], v.base_center);
                o.hold(u.id);
                if !r.spy
                    && let Some(w) = rider
                    && v.contact(r.target).is_some()
                {
                    o.capture(s, w, r.target);
                    o.hold(w.id);
                    r.released = Some(frame);
                    s.insertions.push(r);
                }
            }
            continue;
        }
        if !aboard && (age > 450 || !launch || rider.is_none() || u.passengers > 0) {
            s.insertion_retry = frame.saturating_add(450);
            continue;
        }
        let air = p.get(u.type_id).is_some_and(|t| t.flies);
        let target = v
            .contact(r.target)
            .filter(|e| e.kind.building() && !e.invulnerable);
        let site = target.and_then(|e| approach(sim, v, p, u, e, air));
        if !aboard {
            if let Some(w) = rider
                && site.is_some()
            {
                if u.mission == Some(MissionType::Move) {
                    o.push([Command::Stop { entity_id: u.id }]);
                    s.orders.remove(&u.id);
                }
                o.enter(s, &[w], u.id);
                s.insertions.push(r);
            }
            continue;
        }
        r.boarded = true;
        if age < 2100 && u.mission == Some(MissionType::Unload) {
            s.insertions.push(r);
            continue;
        }
        let mut send = false;
        if age < 2100
            && let (Some(e), Some(at)) = (target, site)
        {
            if waiting && age < 180 && s.mode != Mode::Advance {
                s.insertions.push(r);
                continue;
            }
            if let Some(turn) = r.turning {
                if u.cell == turn || age > 1800 {
                    o.unload(u.id);
                } else {
                    o.move_to_exact(s, u, turn);
                }
                send = true;
            } else if distance_sq(u.cell, at) <= 1 {
                // The unload routine prefers the rear. Take a short step away
                // from the building so the passenger exits toward its door.
                let turn = toward(u.cell, e.cell, -1);
                if !air && turn != u.cell && unit_reaches(sim, p, u, turn, 0) {
                    r.turning = Some(turn);
                    o.move_to_exact(s, u, turn);
                } else {
                    o.unload(u.id);
                }
                send = true;
            } else if let (Some(grid), Some(ty)) = (dangers, p.get(u.type_id)) {
                let fire = grid.fire_at(p, ty);
                if let Some(way) = route::find(
                    sim,
                    grid,
                    &fire,
                    i64::from(u.hp),
                    if air { None } else { reach_of(sim, p, u) },
                    u.cell,
                    at,
                    &[],
                ) && way.lost <= if air { 100 } else { 650 }
                {
                    o.move_to_exact(s, u, way.next_from(u.cell, 2).unwrap_or(at));
                    send = true;
                }
            } else {
                o.move_to_exact(s, u, at);
                send = true;
            }
        }
        if !send {
            if r.target != 0 {
                s.insertion_retry = frame.saturating_add(450);
            }
            if distance_sq(u.cell, v.base_center) <= 64 {
                o.unload(u.id);
            } else {
                o.move_to(s, &[u], v.base_center);
            }
            r.target = 0;
        }
        s.insertions.push(r);
    }
    for raid in &s.insertions {
        if raid.released.is_none() {
            o.hold(raid.carrier);
            o.hold(raid.passenger);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn separate_engineers_board_separate_cars_and_spy_lands_outside_the_base() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=FV\n1=HTK\n2=SHAD\n[FV]\nStrength=200\nSpeed=10\nPassengers=1\nSizeLimit=1\n[HTK]\nStrength=200\nSpeed=8\nPassengers=5\nSizeLimit=1\n[SHAD]\nStrength=200\nSpeed=10\nPassengers=5\nMovementZone=Fly\n[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nStrength=75\nEngineer=yes\n[BuildingTypes]\n0=WAR\n[WAR]\nStrength=1000\nCapturable=yes\nCost=2000\nFactory=UnitType\n")).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let own = |id, name: &str, kind| Own {
        kind,
        type_id: sim.interner().get(name).unwrap(),
        ..engineer_at(id, (10, 10))
    };
    let mut v = huts_view(
        3000,
        vec![
            own(1, "ENGINEER", Kind::Engineer),
            own(2, "ENGINEER", Kind::Engineer),
            own(3, "FV", Kind::Vehicle),
            own(4, "HTK", Kind::Vehicle),
        ],
        vec![],
    );
    v.owner = sim.interner().get("Americans").unwrap();
    v.map_size = (64, 64);
    for (id, cell) in [(60, (40, 30)), (61, (40, 40))] {
        v.seen.push(Seen {
            id,
            cell,
            owner: sim.interner().get("Russians").unwrap(),
            kind: Kind::Building,
            type_id: sim.interner().get("WAR").unwrap(),
            hp: 1000,
            cargo: vec![],
            on_bridge: false,
            invulnerable: false,
        });
    }
    let mut s = ArmyState::default();
    let mut o = Orders::new(v.owner, 1, v.frame);
    run(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut s,
        &mut o,
        &[&v.own[2], &v.own[3]],
        true,
    );
    assert_eq!(s.insertions.len(), 2);
    assert_ne!(s.insertions[0].target, s.insertions[1].target);
    assert_ne!(s.orders[&1].target, s.orders[&2].target);
    assert!(o.held(3) && o.held(4));
    let heli = own(5, "SHAD", Kind::Transport);
    let e = &v.seen[0];
    let pad = approach(&sim, &v, &p, &heli, e, true).unwrap();
    assert!(distance_sq(pad, e.cell) >= 100);
    assert!(distance_sq(approach(&sim, &v, &p, &v.own[2], e, false).unwrap(), e.cell) <= 9);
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
